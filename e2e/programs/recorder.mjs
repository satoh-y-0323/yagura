// recorder.mjs <starts> <received> <answer> <text>: adds its process id and folder to the file
// <starts>, shows <text>, then adds every line it is sent to the file <received> and answers it with
// <answer>. A text, a line or an answer "paint r;g;b" shows as a bar of that colour, so a test can
// look for it on the screen.
import { appendFileSync } from "node:fs";
import { createInterface } from "node:readline";

const [starts, received, answer, text] = process.argv.slice(2);

function painted(line) {
  const colour = /^paint (\d+;\d+;\d+)$/.exec(line)?.[1];
  return colour && `\x1b[48;2;${colour}m          \x1b[0m`;
}

appendFileSync(starts, `${process.pid} ${process.cwd()}\n`);
console.log(painted(text) ?? text);
for await (const line of createInterface({ input: process.stdin })) {
  appendFileSync(received, `${line}\n`);
  if (painted(line)) console.log(painted(line));
  console.log(painted(answer) ?? answer);
}
