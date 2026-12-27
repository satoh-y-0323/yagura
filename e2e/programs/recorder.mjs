// recorder.mjs <starts> <received> <answer> <text>: adds its process id and folder to the file
// <starts>, shows <text>, then adds every key it is sent to the file <received> as it comes and
// answers every line with <answer>. A text, a line or an answer "paint r;g;b" shows as a bar of that
// colour, so a test can look for it on the screen.
import { appendFileSync } from "node:fs";

const [starts, received, answer, text] = process.argv.slice(2);

function painted(line) {
  const colour = /^paint (\d+;\d+;\d+)$/.exec(line)?.[1];
  return colour && `\x1b[48;2;${colour}m          \x1b[0m`;
}

// Without this the terminal keeps what was typed to itself until Enter.
process.stdin.setRawMode(true);
appendFileSync(starts, `${process.pid} ${process.cwd()}\n`);
console.log(painted(text) ?? text);
let line = "";
for await (const keys of process.stdin.setEncoding("utf8")) {
  for (const key of keys.replaceAll("\r", "\n")) {
    appendFileSync(received, key);
    process.stdout.write(key);
    if (key !== "\n") {
      line += key;
      continue;
    }
    if (painted(line)) console.log(painted(line));
    console.log(painted(answer) ?? answer);
    line = "";
  }
}
