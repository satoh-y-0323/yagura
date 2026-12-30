// screens-take.mjs <directory> [scene...]: takes the pictures of the documentation into <directory>,
// and the frames of the moving one, on the screen it was started on. `screens.mjs` starts it. All that
// is shown is made up.
import {
  appendFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

import { frame, row, withApp } from "./app.mjs";
import { button, part, waitFor } from "./webdriver.mjs";

const [out, ...only] = process.argv.slice(2);
/** The size the page is laid out in, and how much sharper than that the pictures are. */
const SIZE = { width: 1200, height: 720 };
const SCALE = 1.5;
const FRAMES_PER_SECOND = 10;
const ROOT = dirname(import.meta.dirname);

const SIDEBAR = part("complementary");
const SETTINGS = part("region", "Settings");
const MAP = part("region", "All windows");
const BOARD = part("region", "Board");
const CHAT = part("complementary", "Chat");

const ESC = "\x1b[";
const paint = (code) => (text) => `${ESC}${code}m${text}${ESC}0m`;
const [bold, dim, green, red, amber, blue] = [1, 2, 32, 31, 33, 36].map(paint);
/** What an agent CLI's screen looks like: a line for each thing done, and what came of it below. */
const did = (tool, what, ...came) => [
  `${green("●")} ${bold(tool)}(${what})`,
  ...came.map((line, n) => `  ${n === 0 ? dim("⎿") : " "}  ${line}`),
  "",
];
const says = (...text) => [
  ...text.map((line, n) => `${n === 0 ? "●" : " "} ${line}`),
  "",
];
// yagura reads the screen as well: these three have what Claude Code's has in each state.
const busy = (doing) => [
  `${amber(`✻ ${doing}…`)} ${dim("(esc to interrupt)")}`,
];
const PROMPT = ["", "❯\u00a0"];
const ask = (title, ...text) => [
  dim("─".repeat(76)),
  ` ${bold(title)}`,
  "",
  ...text.map((line) => `   ${line}`),
  "",
];
const choices = (first, ...others) => [
  ` ${blue(`❯ 1. ${first}`)}`,
  ...others.map((each, n) => `   ${n + 2}. ${each}`),
  "",
  dim(" Esc to cancel"),
];

const bash = (command) => ({ tool_name: "Bash", tool_input: { command } });
const file = (tool_name, file_path) => ({
  tool_name,
  tool_input: { file_path },
});
const question = (text) => ({
  tool_name: "AskUserQuestion",
  tool_input: { questions: [{ question: text }] },
});
const WORKS = "PreToolUse";
const ASKS = "PermissionRequest";
const RESTS = "Stop";
const STATUS = {
  [WORKS]: "running",
  [ASKS]: "waiting_approval",
  [RESTS]: "waiting_input",
  undefined: "idle",
};

const CLAUDE = "Claude Code";
const CODEX = "Codex CLI";
const COPILOT = "GitHub Copilot CLI";
const GROK = "Grok Build";
const MUSE = "Muse Code";
/** The profile of each. */
const CLIS = {
  [CLAUDE]: "claude-code",
  [CODEX]: "codex-cli",
  [COPILOT]: "copilot-cli",
  [GROK]: "grok-build",
  [MUSE]: "muse-code",
};

const MIGRATE = [
  ...did("Read", "migrations/0042_delivery_slots.sql", "31 lines"),
  ...did("Bash", "npm run migrate -- --dry-run", "1 migration to run"),
  ...says("The dry run is clean: one new table and one index."),
];
/**
 * The windows of the pictures: the folder and the name of each, the CLI it stands for, for how many minutes it has
 * been as it is, what it last did, and what its terminal shows. One without a CLI is a shell.
 */
const WINDOWS = [
  {
    folder: "orchard-web",
    name: "Checkout lead",
    vendor: CLAUDE,
    minutes: 12,
    last: [WORKS, file("Edit", "src/checkout/steps/Address.tsx")],
    text: [
      `${bold("❯")} Split the checkout into steps. Keep the coupon.`,
      "",
      ...did("Read", "src/checkout/CheckoutForm.tsx", "412 lines"),
      ...did("Bash", "npm test -- checkout", "38 passed, 2 skipped (4.1s)"),
      ...says(
        "Address, delivery and payment become steps of their",
        "own. The coupon stays in the summary, on every step.",
      ),
      ...did(
        "Edit",
        "src/checkout/steps/Address.tsx",
        "Added 64 lines, removed 3 lines",
        green("+ export function AddressStep({ value, onNext }) {"),
        green("+   const errors = useAddressErrors(value);"),
        green("+   const canGoOn = errors.length === 0;"),
        red("- export function Address(props) {"),
      ),
      ...busy("Moving the address fields"),
    ],
  },
  {
    folder: "orchard-web",
    name: "Refund flow and its emails",
    vendor: CLAUDE,
    minutes: 6,
    last: [
      ASKS,
      question("Which email should go out, the short one or the formal one?"),
    ],
    text: [
      ...did("Read", "src/emails/refund.mjml", "88 lines"),
      ...ask(
        "Which email should go out, the short one or the formal one?",
        "Both say when the money is back.",
      ),
      ...choices("The short one", "The formal one"),
    ],
  },
  {
    folder: "orchard-web",
    name: "Reviewer",
    vendor: CODEX,
    minutes: 1,
    last: [RESTS, {}],
    text: [
      ...says("Read all 14 files of the checkout. Two things to change:"),
      "  1. The postal code is checked twice.",
      "  2. The delivery step keeps the old price.",
      ...PROMPT,
    ],
  },
  {
    folder: "orchard-web",
    name: "Header",
    vendor: COPILOT,
    minutes: 8,
    last: [WORKS, file("Edit", "src/layout/Header.css")],
    text: [
      ...did("Read", "src/layout/Header.css", "120 lines"),
      ...busy("Fixing the wrap at narrow widths"),
    ],
  },
  {
    folder: "orchard-web",
    name: "Dev server",
    minutes: 52,
    text: [
      "> orchard-web@4.12.0 dev",
      "> vite",
      "",
      `  ${green("ready")} in 412 ms`,
      "  Local: http://localhost:5173/",
      "",
      "$ ",
    ],
  },
  {
    folder: "orchard-api",
    name: "Migrations",
    vendor: CODEX,
    minutes: 14,
    last: [ASKS, bash("npm run migrate")],
    text: [
      ...MIGRATE,
      ...ask("Run this command?", "npm run migrate"),
      ...choices("Yes", "Yes, and do not ask again", "No"),
    ],
  },
  {
    folder: "orchard-api",
    name: "Orders API",
    vendor: CLAUDE,
    minutes: 3,
    last: [WORKS, bash("npm test -- slots")],
    text: [
      ...did("Edit", "test/slots.test.ts", "Added 41 lines"),
      ...busy("Writing tests for delivery slots"),
    ],
  },
  {
    folder: "orchard-api",
    name: "Search index",
    vendor: MUSE,
    minutes: 27,
    last: [WORKS, bash("npm run reindex")],
    text: [
      ...did("Bash", "npm run reindex", "18,204 of 52,000 products"),
      ...busy("Rebuilding the index"),
    ],
  },
  {
    folder: "orchard-api",
    name: "Invoice PDF",
    vendor: GROK,
    minutes: 9,
    last: [WORKS, file("Write", "src/invoice/layout.ts")],
    text: busy("Laying out the totals"),
  },
  {
    folder: "mobile-app",
    name: "Push tokens",
    vendor: CLAUDE,
    minutes: 5,
    last: [WORKS, file("Edit", "lib/push/tokens.dart")],
    text: busy("Fixing how tokens renew"),
  },
  {
    folder: "mobile-app",
    name: "Offline cache",
    vendor: CODEX,
    minutes: 16,
    last: [WORKS, bash("flutter test test/cache")],
    text: busy("Trying it with no network"),
  },
  {
    folder: "mobile-app",
    name: "Dark mode",
    vendor: COPILOT,
    minutes: 11,
    last: [WORKS, file("Edit", "lib/theme/colors.dart")],
    text: busy("Moving the colors to one place"),
  },
  {
    folder: "infra",
    name: "Terraform plan",
    vendor: GROK,
    minutes: 34,
    last: [WORKS, bash("terraform plan -out=next.tfplan")],
    text: busy("Counting the resources that change"),
  },
  {
    folder: "infra",
    name: "Backups",
    minutes: 39,
    text: ["$ ls backups | tail -1", "2026-12-30.tar.zst", "$ "],
  },
];

/** Has the application offer the CLIs it knows, each started as a sample program. */
function offerSamples(app, names = [...Object.values(CLIS), "shell"]) {
  const from = join(ROOT, "profiles");
  const to = join(app.home, "profiles");
  const work = join(app.home, "work");
  for (const each of [to, work]) mkdirSync(each);
  const bridge = join(process.env.E2E_BIN_DIR, "yagura-mcp.exe");
  const commandOf = (name) =>
    JSON.stringify(app.program("sample.mjs", name, bridge, work));
  const task = [
    "schema = 1",
    'display_name = "Task"',
    'detection = "claude-code"',
    `command.default = ${commandOf(TASK)}`,
  ];
  if (names.includes(TASK))
    writeFileSync(join(to, `${TASK}.toml`), task.join("\n"));
  for (const name of names.filter((each) => each !== TASK)) {
    const text = readFileSync(join(from, `${name}.toml`), "utf8");
    // The shell stays what it is.
    const own = text.replace(
      /^default = \["\w+"\]$/m,
      () => `default = ${commandOf(name)}`,
    );
    if (own === text && name !== "shell")
      throw new Error(`${name}.toml would start the CLI itself`);
    writeFileSync(join(to, `${name}.toml`), own);
  }
  app.isolated.env.YAGURA_PROFILES_DIR = to;
}

/** `text` without the cursor, which would blink in some pictures and not in others. */
const shown = (text) => `${ESC}?25l${text.join("\r\n")}`;

/** The windows of the sample programs in `app`, and what they are told to do. */
class Stage {
  #app;
  #ids = new Map();

  constructor(app) {
    this.#app = app;
  }

  #add(name, kind, line) {
    const path = join(this.#app.home, "work", `${this.#ids.get(name)}-${kind}`);
    appendFileSync(path, `${JSON.stringify(line)}\n`);
  }

  /** Takes in a window that something else than `open` opened. */
  know(name, id) {
    this.#ids.set(name, id);
  }

  id(name) {
    return this.#ids.get(name);
  }

  async open({ folder, name, vendor }) {
    const cwd = join(this.#app.home, folder);
    mkdirSync(cwd, { recursive: true });
    const bridge = join(process.env.E2E_BIN_DIR, "yagura-mcp");
    const work = join(this.#app.home, "work");
    const command = this.#app.program("worker.mjs", bridge, work);
    const { window_id } = await this.#app.page.run(
      `return globalThis.__TAURI_INTERNALS__.invoke("open_window", arguments[0]);`,
      {
        command,
        cwd,
        name,
        vendor,
        detection: vendor === undefined ? "generic-shell" : "claude-code",
      },
    );
    this.#ids.set(name, window_id);
  }

  /** For how many minutes each of `windows` has been as it is, by its id. */
  ages(windows) {
    return Object.fromEntries(
      windows.map(({ name, minutes }) => [this.#ids.get(name), minutes]),
    );
  }

  /** Has the window `name` show `text`, and nothing else come of it. */
  draw(name, text) {
    this.#add(name, "orders", [shown(text)]);
  }

  /** Has the window `name` show `text` and run the hook of `event`, if there is one. */
  async show(name, text, [event, input] = []) {
    if (event) this.#add(name, "orders", [shown(text), event, input]);
    else this.draw(name, text);
    await waitFor(
      `${name} to be ${STATUS[event]}`,
      async () => (await this.#app.told(name)).status === STATUS[event],
    );
  }

  /** Has the window `name` ask yagura to use `tool`, and returns what tells its answer. */
  use(name, tool, args) {
    const answers = join(
      this.#app.home,
      "work",
      `${this.#ids.get(name)}-calls-answers`,
    );
    const answered = () =>
      existsSync(answers)
        ? readFileSync(answers, "utf8").split("\n").slice(0, -1)
        : [];
    const before = answered().length;
    this.#add(name, "calls", [tool, args]);
    return async () => {
      await waitFor(`the answer to ${tool}`, () => answered().length > before);
      const { result } = JSON.parse(answered()[before]);
      const [{ text }] = result.content;
      if (result.isError) throw new Error(`${tool}: ${text}`);
      return JSON.parse(text);
    };
  }
}

/**
 * Has the page show the pictures' size and sharpness, tell each window's state as old as `minutes`
 * says by its id, and say `C:\Users\you` where this computer's paths are. Then it is loaded anew,
 * for the page learns all this as it starts.
 */
async function dress(app, minutes = {}, scale = SCALE) {
  const { connection } = app.page;
  const called = app.isolated.env.YAGURA_INSTANCE;
  const hidden = [
    [app.home, "C:\\Users\\you"],
    [process.env.E2E_BIN_DIR, "C:\\Program Files\\yagura"],
    [`yagura-${called}`, "yagura"],
  ];
  await connection.call("Emulation.setDeviceMetricsOverride", {
    ...SIZE,
    deviceScaleFactor: scale,
    mobile: false,
  });
  // Every picture is taken in the forenoon.
  const later = ((46 - new Date().getUTCHours()) % 24) - 12;
  await connection.call("Emulation.setTimezoneOverride", {
    timezoneId: `Etc/GMT${later > 0 ? "-" : "+"}${Math.abs(later)}`,
  });
  await connection.call("Page.enable");
  await connection.call("Page.addScriptToEvaluateOnNewDocument", {
    source: `{
        const minutes = ${JSON.stringify(minutes)};
        const hidden = ${JSON.stringify(hidden)};
        const now = Date.now();
        let skipped = 0;
        // One time is told again and again.
        const ages = new Map();
        const age = (at, id) =>
          ages.getOrInsertComputed(at, () =>
            at < now ? at - (minutes[id] ?? 0) * 60_000 : at + skipped,
          );
        const dressed = (key, value) => {
          if (typeof value === "string")
            return hidden.reduce((text, [from, to]) => text.replaceAll(from, to), value);
          // A command of the sample that stands for a CLI, as that CLI's own.
          if (Array.isArray(value) && value[1]?.endsWith?.("sample.mjs"))
            return [value[2].split("-")[0], ...value.slice(5)];
          if (value?.status_at_ms) {
            const { window_id: id, status_detail: detail } = value;
            value.status_at_ms = age(value.status_at_ms, id);
            if (detail?.at_ms) detail.at_ms = age(detail.at_ms, id);
          }
          return value;
        };
        // For the moving picture, in which time passes as \`skip\` says and is told at once.
        const clock = Date.now;
        globalThis.skip = (ms) => (skipped += ms);
        Date.now = () => clock() + skipped;
        // The page looks at the clock each 5_000 ms: CLOCK_TICK_MS in AppShell.svelte.
        const every = globalThis.setInterval;
        globalThis.setInterval = (call, ms, ...args) => every(call, ms === 5_000 ? 100 : ms, ...args);
        // All that the page is told comes through here, but for what terminals show.
        const { callbacks } = globalThis.__TAURI_INTERNALS__;
        callbacks.set = (id, callback) =>
          Map.prototype.set.call(callbacks, id, (told) =>
            callback(
              told instanceof ArrayBuffer || told === undefined
                ? told
                : JSON.parse(JSON.stringify(told), dressed),
            ));
      }`,
  });
  await app.page.run("globalThis.isOld = true;");
  await connection.call("Page.reload");
  await waitFor("the page to be loaded anew", () =>
    app.page
      .run("return !globalThis.isOld && document.readyState === 'complete'")
      .catch(() => false),
  );
  await app.page.find(part("navigation"));
}

/** Fails if the page has something of this computer in it, before that gets into a picture. */
async function checkMadeUp({ home, page }) {
  const words = await page.run(
    `const fields = document.querySelectorAll("input, textarea");
     return [document.body.innerText, ...Array.from(fields, ({ value }) => value)].join("\\n");`,
  );
  const { E2E_BIN_DIR, USERNAME } = process.env;
  const own = [home, homedir(), ROOT, E2E_BIN_DIR, USERNAME].find((each) =>
    words.toLowerCase().includes(each.toLowerCase()),
  );
  if (own !== undefined)
    throw new Error(`a picture would show “${own}” of this computer`);
}

/** Saves what the page shows as the picture `name`, with nothing under the pointer. */
async function take(app, name) {
  const { page } = app;
  await page.clickAt(1, 1, 0);
  await page.run("document.activeElement?.blur()");
  await checkMadeUp(app);
  writeFileSync(join(out, `${name}.png`), await page.screenshot());
  console.log(`screens: ${name}`);
}

/** Opens the sample windows, each as it is in the pictures, but those in `other` as told there. */
async function setUp(app, other = {}) {
  await app.connected();
  const stage = new Stage(app);
  for (const each of WINDOWS) await stage.open(each);
  for (const { name, ...each } of WINDOWS) {
    const { text, last } = { ...each, ...other[name] };
    await stage.show(name, text, last);
  }
  return stage;
}

/** A window at work with others waiting, every window at once, the chat, and what yagura asks. */
async function windows(app) {
  const { page } = app;
  const stage = await setUp(app);
  await dress(app, stage.ages(WINDOWS));
  await page.click(row("Checkout lead"));
  for (const theme of ["Light", "Dark"]) {
    await app.chooseTheme(theme);
    await page.find(frame("Checkout lead"));
    await take(app, `window-${theme.toLowerCase()}`);
  }
  await page.click(button("See all windows", frame("Checkout lead")));
  await page.find(MAP);
  await take(app, "see-all");
  await page.click(button(/^Back to one/));
  await page.waitGone(MAP);

  const post = (name, body) => stage.use(name, "send_chat", { body })();
  await post(
    "Reviewer",
    [
      "I read the checkout. Two things to change:",
      "- the postal code is checked twice",
      "- `DeliveryStep` keeps the old price after a change of country",
    ].join("\n"),
  );
  await post("Checkout lead", "I will do both. The check moves to the form.");
  await page.click(button(/^Chat/, SIDEBAR));
  await page.click(button(undefined, part("heading", undefined, CHAT)));
  await page.click(part("menuitemradio", /^orchard-web/));
  await page.fill(part("textbox", /^Message to /, CHAT), "Yes, please.");
  await page.click(button("Send", CHAT));
  await post(
    "Reviewer",
    "@user Should delivery slots that are over be shown in grey, or hidden?",
  );
  await page.find(part("article", /^Asks you: /, CHAT));
  await take(app, "chat");
  await page.click(button(/^Chat/, SIDEBAR));
  await page.waitGone(CHAT);

  stage.use("Checkout lead", "close_window", {
    window_id: stage.id("Reviewer"),
  });
  await page.find(part("region", /^Checkout lead wants to/));
  await take(app, "approval");
}

const LEAD = WINDOWS[0];
/**
 * The profile of the task windows. The CLIs' own tell a window who it is in ways that the samples do
 * not know.
 */
const TASK = "task";
/** The tasks of the plan on the Board; one with a `window` is started in that window. */
const TASKS = [
  { id: "split", title: "Split the form into three steps", window: "Steps" },
  { id: "slots", title: "Accept a delivery slot", window: "Delivery slots" },
  { id: "email", title: "Send the refund email", window: "Refund emails" },
  { id: "order", title: "Show the order beside the steps", window: "Order" },
  { id: "old", title: "Remove the old form", window: "Cleanup" },
  {
    id: "review",
    title: "Review the checkout end to end",
    after: ["split", "slots", "email", "order", "old"],
  },
  { id: "note", title: "Write the release note", after: ["review"] },
];

/** A plan with tasks done, under way and still to come. */
async function board(app) {
  const { page } = app;
  await app.connected();
  const stage = new Stage(app);
  await stage.open(LEAD);
  await stage.show(LEAD.name, LEAD.text, LEAD.last);
  const { plan_id: planId } = await stage.use(LEAD.name, "create_plan", {
    title: "Checkout in three steps",
    tasks: TASKS.map(({ id, title, after = [] }) => ({
      task_id: id,
      title,
      depends_on: after,
      writes: [],
      profile: TASK,
    })),
  })();
  await page.click(button(/^Board/, SIDEBAR));
  const approve = button("Approve plan", BOARD);
  await page.find(approve);
  await waitFor("the plan to be approved", async () => {
    // It moves while the plan is still arriving, and a click can miss it then.
    if ((await page.shown(approve)).length === 0) return true;
    await page.click(approve);
    return false;
  });
  for (const { id, window: name } of TASKS.filter((each) => each.window)) {
    const { window_id } = await stage.use(LEAD.name, "open_task_window", {
      plan_id: planId,
      task_id: id,
      name,
    })();
    stage.know(name, window_id);
    await stage.show(name, busy("Working"), [WORKS, bash("npm test")]);
  }
  for (const name of ["Steps", "Delivery slots"]) {
    const report = { outcome: "succeeded", summary: "All tests pass." };
    await stage.use(name, "send_report", report)();
    await stage.show(name, PROMPT, [RESTS, {}]);
  }
  const email = "Which email should go out, the short one or the formal one?";
  await stage.show(
    "Refund emails",
    [...ask(email), ...choices("The short one", "The formal one")],
    [ASKS, question(email)],
  );
  await dress(app, stage.ages([LEAD, { name: "Refund emails", minutes: 12 }]));
  await app.chooseTheme("Light");
  await page.click(button(/^Board/, SIDEBAR));
  await page.find(BOARD);
  await take(app, "board");
}

/** What there is before the first window, and what agents may do by themselves. */
async function settings(app) {
  const { page } = app;
  await app.connected();
  await dress(app);
  await app.chooseTheme("Dark");
  await page.find(part("region", "New window"));
  await take(app, "first-window");
  await app.chooseTheme("Light");
  await page.click(button(/^Settings/, SIDEBAR));
  await page.click(button("Permissions", SETTINGS));
  await waitFor(
    "the permissions to be read",
    async () =>
      (await page.shown(part("switch", undefined, SETTINGS))).length > 0,
  );
  await take(app, "permissions");
}

/** The CLIs on that page. The others' rows list so much that nothing else fits beside them. */
const REGISTERING = [CLIS[CLAUDE], CLIS[COPILOT]];

/** The page that registers yagura with a CLI. */
async function integrations(app) {
  const { page } = app;
  await app.connected();
  await dress(app);
  await app.chooseTheme("Light");
  await page.click(button(/^Settings/, SIDEBAR));
  await page.click(button("Integrations", SETTINGS));
  await waitFor(
    "the CLIs to be read",
    async () =>
      (await page.drawn(SETTINGS)).filter(({ text }) =>
        /^(Registered|Not registered)$/.test(text),
      ).length === REGISTERING.length,
  );
  await take(app, "integrations");
}

/**
 * Takes frames while `play` runs, and writes each with how long it shows, as FFmpeg's concat reads
 * them. `play` gets what moves a drawn pointer onto a part and clicks it: the real one is not in a
 * picture.
 */
async function film(app, directory, play) {
  const { page } = app;
  mkdirSync(directory, { recursive: true });
  await page.run(
    `const pointer = document.createElement("div");
     pointer.id = "pointer";
     pointer.innerHTML = '<svg width="22" height="26" viewBox="0 0 22 26"><path d="M2 2v18l5-4 3 8 4-2-3-7h7z" fill="#fff" stroke="#000" stroke-width="1.5"/></svg>';
     pointer.style.cssText = "position: fixed; z-index: 99999; left: 0; top: 0; pointer-events: none; transition: translate 0.6s ease-in-out;";
     document.body.append(pointer);`,
  );
  const point = (x, y) =>
    page.run(
      `document.getElementById("pointer").style.translate = arguments[0];`,
      `${x}px ${y}px`,
    );
  const click = async (wanted) => {
    const { left, top, right, bottom } = await page.box(wanted);
    await point((left + right) / 2, (top + bottom) / 2);
    await sleep(900);
    await page.click(wanted);
  };
  // Off the list, which stays as it is while the pointer is on it.
  const leave = async () => {
    await point(700, 560);
    await sleep(700);
    await page.clickAt(1, 1, 0);
  };
  await leave();
  const shots = [];
  let isOver = false;
  const take = async () => {
    while (!isOver) {
      const at = performance.now();
      await checkMadeUp(app);
      const png = await page.send("GET", "/screenshot");
      const name = `${String(shots.length).padStart(4, "0")}.png`;
      writeFileSync(join(directory, name), png, "base64");
      shots.push({ name, at });
      await sleep(
        Math.max(0, at + 1000 / FRAMES_PER_SECOND - performance.now()),
      );
    }
  };
  const taking = take();
  // It is awaited below, but it may fail before that.
  taking.catch(() => {});
  try {
    await play(click, leave);
  } finally {
    isOver = true;
    await taking;
  }
  const list = shots.map(({ name, at }, n) => {
    const seconds = ((shots[n + 1]?.at ?? at + 100) - at) / 1000;
    return `file '${name}'\nduration ${seconds.toFixed(3)}\n`;
  });
  writeFileSync(join(directory, "frames.txt"), list.join(""));
  console.log(`screens: ${shots.length} frames`);
}

/** A window comes to wait and its light gets brighter; the user answers it, and looks at them all. */
async function moving(app) {
  const { page } = app;
  const works = (doing, last) => ({ text: busy(doing), last: [WORKS, last] });
  const stage = await setUp(app, {
    Migrations: {
      text: [...MIGRATE, ...busy("Checking the plan")],
      last: [WORKS, file("Read", "migrations/0042_delivery_slots.sql")],
    },
    "Refund flow and its emails": works(
      "Writing the refund email",
      file("Edit", "src/emails/refund.mjml"),
    ),
    Reviewer: works("Reading the checkout", bash("git diff main")),
  });
  await dress(app, stage.ages(WINDOWS), 1);
  await app.chooseTheme("Dark");
  await page.click(row(LEAD.name));
  await page.run("document.activeElement?.blur()");
  const sampleOf = (called) => WINDOWS.find(({ name }) => name === called);
  const { name, text, last } = sampleOf("Migrations");
  const next = sampleOf("Refund flow and its emails");
  await film(
    app,
    join(process.env.E2E_RESULTS_DIR, "frames"),
    async (click, leave) => {
      await sleep(1500);
      await stage.show(name, text, last);
      await sleep(1200);
      // Fourteen minutes in three seconds.
      for (let minute = 0; minute < 14; minute += 1) {
        await page.run("skip(60_000);");
        await sleep(200);
      }
      await sleep(1200);
      await click(row(name));
      await sleep(1800);
      // The answer is picked, and then given.
      const picked = `${ESC}7m`;
      stage.draw(
        name,
        text.map((line) => (line.includes("❯ 1.") ? picked + line : line)),
      );
      await sleep(900);
      await stage.show(
        name,
        [
          ...MIGRATE,
          ...did(
            "Bash",
            "npm run migrate",
            "0042_delivery_slots applied (0.8s)",
          ),
          ...busy("Writing the types of the new table"),
        ],
        [WORKS, file("Write", "src/db/types.ts")],
      );
      await leave();
      await sleep(1500);
      await stage.show(next.name, next.text, next.last);
      for (let minute = 0; minute < next.minutes; minute += 1) {
        await page.run("skip(60_000);");
        await sleep(200);
      }
      await sleep(800);
      await click(button("See all windows", frame(name)));
      await page.find(MAP);
      await sleep(3500);
    },
  );
}

const SCENES = {
  windows: [windows],
  board: [board, [CLIS[CLAUDE], TASK]],
  settings: [settings],
  integrations: [integrations, REGISTERING],
  moving: [moving],
};

const known = Object.keys(SCENES);
if (!only.every((name) => known.includes(name)))
  throw new Error(`the scenes are ${known.join(", ")}`);
for (const name of only.length > 0 ? only : known) {
  const [scene, clis] = SCENES[name];
  await withApp(`screens-${name}`, scene, {
    beforeStart: (app) => offerSamples(app, clis),
  });
}
