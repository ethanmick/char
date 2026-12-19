// React's scheduler needs a macrotask source. JSCore has no browser event loop.
// Esbuild injects this binding into the SDK only, never into plugin globals.
const queue = [];
export function setImmediate(callback) {
  queue.push(callback);
}
export function drain(microtasks) {
  for (let i = 0; i < 128; i++) {
    const task = microtasks.shift() || queue.shift();
    if (!task) return;
    task();
  }
  throw Error("Component failed to settle");
}
