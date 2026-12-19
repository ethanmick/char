import { build } from "esbuild";
import fs from "node:fs";
import path from "node:path";
const dir = process.argv[2] || "dist";
fs.mkdirSync(dir, { recursive: true });
const packages = new Set();
const result = await build({
  inject: ["./queue.js"],
  entryPoints: ["index.js"],
  bundle: true,
  platform: "browser",
  format: "iife",
  globalName: "Char",
  minify: true,
  metafile: true,
  legalComments: "none",
  define: { "process.env.NODE_ENV": '"production"' },
  outfile: path.join(dir, "react.js"),
});
for (const file of Object.keys(result.metafile.inputs)) {
  const pkg = file.match(/^node_modules\/(?:@[^/]+\/)?[^/]+/)?.[0];
  if (pkg) packages.add(pkg);
}
fs.writeFileSync(
  path.join(dir, "notices.txt"),
  [...packages].map((dir) => {
    const license = fs.readdirSync(dir).find((x) => /^license(\.md|\.txt)?$/i.test(x));
    if (!license) throw new Error("Missing license for " + dir);
    return dir.slice(13) + "\n" + fs.readFileSync(path.join(dir, license), "utf8");
  }).join("\n"),
);
