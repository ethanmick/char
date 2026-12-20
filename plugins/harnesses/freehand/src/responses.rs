//! Stateless Responses requests. Only a completed stream may authorize a new command.
use super::*;
use eventsource_stream::Eventsource;
use futures_util::StreamExt;

pub const ENDPOINT: &str = "https://api.openai.com/v1/responses";
fn transport(e: impl ToString) -> Failure {
    Failure::new(
        "freehand.responses.stream",
        "The connection ended before Freehand finished. Check the conversation before continuing.",
        e,
    )
}
fn rejected(status: u16, code: &str) -> Failure {
    let message = match (status, code) {
        (
            _,
            "subscription_sharing_usage_limit_exceeded" | "subscription_sharing_usage_unavailable",
        ) => "ChatGPT plan usage is unavailable. Check Manage usage in Freehand settings.",
        (401 | 403, _) => "Check your sign-in or API key in Freehand settings and try again.",
        (429, _) => "OpenAI’s usage limit was reached. Check your usage before trying again.",
        (_, "model_not_found") => {
            "Astra 6.3 is unavailable for this account. Check your access in Freehand settings."
        }
        (_, "context_length_exceeded") => {
            "The context is full. Shorten transcript.json or start another chat."
        }
        _ => {
            "Freehand couldn’t complete the request. Check your connection and account, then try again."
        }
    };
    let code = code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(80)
        .collect::<String>();
    let site = match (status, code.as_str()) {
        (401, _) => "freehand.responses.unauthorized",
        (_, "context_length_exceeded") => "freehand.responses.overflow",
        (400 | 422, _) | (_, "invalid_request_error" | "invalid_tool_call") => {
            "freehand.responses.invalid"
        }
        _ => "freehand.responses.request",
    };
    Failure::new(
        site,
        message,
        format!("POST /v1/responses {MODEL} high, HTTP {status}, {code}"),
    )
}

impl Job {
    pub fn request(&self, ctx: &Context, body: &Value) -> Result<Value> {
        let mut rejected_token = None;
        loop {
            let (key, binding) = self.credential(rejected_token.as_deref())?;
            if ctx.account != binding {
                return Err(Failure::new(
                    "freehand.account.changed",
                    "Restore the original billing account or start a new chat.",
                    "credential binding changed during turn",
                ));
            }
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(io)?;
            let cancelled = async {
                while !self.cancelled() {
                    tokio::time::sleep(Duration::from_millis(40)).await;
                }
            };
            let result = rt.block_on(async {
                tokio::select! {
                    r = self.stream(&key, body) => r,
                    _ = cancelled => Err(stopped())
                }
            });
            if result
                .as_ref()
                .is_err_and(|e| e.site == "freehand.responses.unauthorized")
                && self.settings.mode == Mode::ChatGPT
                && rejected_token.is_none()
            {
                rejected_token = Some(key);
                continue;
            }
            return result;
        }
    }
    async fn stream(&self, key: &str, body: &Value) -> Result<Value> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(300))
            .build()
            .map_err(transport)?;
        let response = client
            .post(self.endpoint())
            .bearer_auth(key)
            .header(
                "session_id",
                body["prompt_cache_key"].as_str().unwrap_or_default(),
            )
            .json(body)
            .send()
            .await
            .map_err(transport)?;
        let status = response.status();
        if !status.is_success() {
            let data = response.json::<Value>().await.unwrap_or_default();
            return Err(rejected(
                status.as_u16(),
                data["error"]["code"].as_str().unwrap_or("request_error"),
            ));
        }
        let visible = body["tools"].as_array().is_some_and(|a| !a.is_empty());
        let mut stream = response.bytes_stream().eventsource();
        let mut buffered = String::new();
        let mut last = Instant::now();
        let mut started = false;
        let mut output_index = None;
        while let Some(event) = stream.next().await {
            let data = event.map_err(|_| transport("invalid SSE frame"))?.data;
            if data == "[DONE]" {
                break;
            }
            let mut v: Value = serde_json::from_str(&data).map_err(transport)?;
            match v["type"].as_str().unwrap_or_default() {
                "response.output_text.delta" | "response.refusal.delta" if visible => {
                    let index = v["output_index"].as_u64();
                    if output_index != index {
                        if !buffered.is_empty() {
                            self.emit(Output::Text(std::mem::take(&mut buffered)))?
                        }
                        started = false;
                        output_index = index;
                    }
                    buffered.push_str(v["delta"].as_str().unwrap_or_default());
                    if !started || last.elapsed() > Duration::from_millis(75) {
                        let text = std::mem::take(&mut buffered);
                        self.emit(if started {
                            Output::Text(text)
                        } else {
                            Output::Message(text)
                        })?;
                        started = true;
                        last = Instant::now();
                    }
                }
                "response.completed" => {
                    if !buffered.is_empty() {
                        self.emit(Output::Text(buffered))?
                    }
                    let resp = &v["response"];
                    if resp["status"] != "completed" || !resp["output"].is_array() {
                        return Err(transport("invalid completed response"));
                    }
                    let mut text = String::new();
                    let mut calls = false;
                    for item in resp["output"].as_array().unwrap() {
                        calls |= item["type"] == "function_call";
                        for part in item["content"].as_array().into_iter().flatten() {
                            text.push_str(
                                part["text"]
                                    .as_str()
                                    .or_else(|| part["refusal"].as_str())
                                    .unwrap_or_default(),
                            )
                        }
                    }
                    if visible && !started && !text.is_empty() {
                        self.emit(Output::Message(text.clone()))?
                    }
                    if !calls && text.trim().is_empty() {
                        return Err(transport("empty response"));
                    }
                    return Ok(v["response"].take());
                }
                "response.failed" | "error" | "response.incomplete" => {
                    let code = v["response"]["error"]["code"]
                        .as_str()
                        .or_else(|| v["code"].as_str())
                        .unwrap_or("incomplete");
                    return Err(rejected(200, code));
                }
                _ => (),
            }
        }
        Err(transport("stream closed without response.completed"))
    }
}
