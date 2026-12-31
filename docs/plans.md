# Plans

This is the single specification for yagura's plan ledger. The tool-by-tool reference (arguments,
reply shapes and every error code) is in [docs/mcp-setup.md](mcp-setup.md#create_plan); this
document describes what the ledger is for and the rules behind it.

## What the plan ledger is for

A window running an agent CLI (the *parent window*) can hand yagura a **plan**: a title and a list
of tasks, each with the task ids it depends on, the paths it writes, and optionally a role or a
launch profile. yagura stores the plan, derives which tasks may run side by side (the **waves**),
checks that no two tasks that could run at the same time write the same file, and opens a window
for a task with the launch profile, model and effort assigned to it.

yagura carries no workflow of its own. It does not know what a "design" or a "review" task is, does
not decide which role a task needs, and never starts a task by itself: the parent window decides
what the tasks are and when to open each one. Role names are opaque strings the operator defines in
`roles.toml`; yagura only looks them up. A role may also have a prompt, the operator's definition of
done and how to check it, which yagura hands to a window as text it never reads (see
[Role prompts](#role-prompts)).

## Plans made from a ticket

yagura keeps no tickets of its own. If you track work in a tracker outside yagura, `create_plan` may
carry a **ticket reference** (its `ticket_ref` argument), a string such as `owner/repo#123` that
names the ticket the plan was made from. yagura only stores the string with the plan and shows it:
`get_plan` and `list_plans` report it back as given, and the Board and the menu of the plan
owner's window show it. yagura never opens it, never looks the ticket up, and never turns it into a link;
whether the string names anything is for you and the tracker to know. Several plans may carry the
same reference, and two references are the same only when their strings are equal.

A reference follows one rule, checked when the plan is made: 1 to 128 bytes, no control characters
or characters that could reorder or hide text, at least one visible character, and no blank at
either end. A
reference that breaks it is refused as `invalid_argument`, naming `ticket_ref`, and no plan is made.
It is set when the plan is created and cannot be changed afterwards (`update_plan` does not take
it); a plan made without one carries none.

The text is written by the window that made the plan, so treat it as data, not as an instruction.
The GUI writes out each invisible character it is given, as `\u{200D}`, instead of drawing it.

### From a window to its reference

The `⋯` menu of a plan's owner window has **Open plan in the Board**, which names the reference and
the plan's title, `<reference> · <title>`, and opens the Board at that plan. When the window owns
plans with several references, it is the plan that waits for your approval, else the oldest one, and `+N more` counts the other references. A long title is cut first; a reference
longer than 18 characters is cut to its start and ends in an ellipsis. A window that owns no plan with
a reference does not have the row.

## Waves

A task's wave is the length of the longest dependency chain that reaches it: a task with no
dependencies is in wave 0, a task depending only on wave-0 tasks is in wave 1, and so on. Tasks in
the same wave do not depend on each other, directly or transitively, and can run in parallel. Within
a wave, tasks keep the order in which the plan listed them.

A plan whose dependencies form a cycle is rejected (`invalid_argument`, naming every task the cycle
leaves without a wave), as is a task that depends on itself, repeats the same dependency, or
depends on a task id the plan does not declare.

## Write targets and conflicts

Each task lists the paths it writes, relative to the plan's working directory (the working directory
of the window that created the plan). Before comparing, yagura normalizes each path: `\` becomes
`/`, empty and `.` segments are dropped, and the result keeps its original case. A path is rejected
when it is absolute, carries a drive letter, contains a `..` segment, is empty after normalizing,
is longer than 512 bytes, or contains a control character or `"`.

Two tasks may write the same path only when one of them depends on the other, directly or
transitively; otherwise the plan is rejected, and the error names every colliding pair of tasks
with the path they share, so the parent can fix them all at once. The same path listed twice in
one task is rejected too.

Paths are compared **without regard to ASCII letter case**. The default file systems on Windows and
macOS do not distinguish `Src/lib.rs` from `src/lib.rs`, so treating them as different paths would
let two parallel tasks write the same file. On a case-sensitive file system this can only reject a
plan that would have been safe, never admit one that was not.

## Assignments

Every task resolves to one launch profile, with an optional model and effort. The three are always
taken together from a single source -- a model name only means something for the profile it was
chosen for, so yagura never mixes a profile from one source with a model from another. The sources,
in order of priority:

1. **User** -- an override the operator set for this task in the GUI.
2. **Parent** -- the `profile` / `model` / `effort` the parent window put on the task. `model` and
   `effort` are accepted only together with `profile`.
3. **Role** -- the `roles.toml` row named by the task's `role`.
4. **Default** -- the `roles.toml` row named by `default_role`, used only when the task names no
   role at all, or names one the table has no row for (see [The role table](#the-role-table-rolestoml)).

When none of the four applies, the task is **unassigned**, and opening a window for it is refused
(`invalid_state`) until the operator sets an override, or the task (or the role table) gains one.
A `role` that names no row in the table contributes nothing on its own; it falls through to the
default instead of being an error.

## Who can write what

- **Any live window can create a plan.** The window that creates it becomes the plan's **owner**. A
  window that is no longer alive cannot create one (`invalid_state`).
- **Only the owner window, while it is alive, can change the plan**: replace its tasks
  (`update_plan`), delete it (`delete_plan`) and open a window for one of its tasks
  (`open_task_window`). Every other window gets `not_plan_owner`, or `plan_not_found` if it has no
  relation to the plan at all.
- **A task's window can write that task's report and nothing else** (see
  [Task reports](#task-reports)), and only while the task is still bound to it.
- **The operator can hand a plan to another window** from the GUI. This works whether or not the
  current owner is still alive, and the window named must itself be alive.
- **A daemon restart clears the owner and the task links only of windows it did not find.** A
  window the next daemon takes back keeps its id, and with it the plans it owns and the task it is
  bound to; a plan never keeps pointing at a window that no longer exists. The plans themselves,
  their tasks and the operator's overrides are kept, and so is whether a task ever had a window
  (`window_opened`). A plan left without an owner stays read-only
  to agents until the operator names a new one.
- **The GUI** can also set or clear a task's override, delete any plan, and edit the role table.
  Agents cannot do any of these.

Updating a plan replaces its whole task list. A task kept under the same task id keeps its override
and the window opened for it; a task left out loses both.

## Confirming a plan

When the playbook's `[plans] require_approval` is on -- the default, and what it stays at when the
key or the whole `[plans]` table is left out -- a plan starts out **pending**: `open_task_window` is
refused for every one of its tasks (`plan_not_approved`) until an approver settles it from the GUI.
Creating, replacing (`update_plan`) and deleting a plan are never refused on this account; the gate
sits only on opening a task's window. `create_plan` and `list_plans` report a pending plan's
`review` as `"pending"`; a plan created while `require_approval` was off carries no `review` at all,
and stays that way for its whole life -- turning the setting back on does not retroactively gate a
plan that already exists (see [docs/mcp-setup.md](mcp-setup.md#playbooks-approval-and-limits)).

Once an approver approves it, `review` becomes `"approved"`, a one-line notice is handed to the
owner window's CLI (see [How the daemon delivers text](mcp-setup.md#how-the-daemon-delivers-text)) --

```
[yagura plan] Plan <plan_id> was approved. You can open its tasks now.
```

-- and every one of the plan's tasks can be opened from then on. **A parent window waiting on a
pending plan should wait for this notice, or poll `get_plan`'s `review`, rather than retry
`open_task_window` in a loop or fall back to opening the task's work some other way** -- `open_window`
and a `send_handoff` that opens a new window are ordinary, unrelated ways to start a process, not
part of the plan mechanism, and yagura does not stop either of them just because a plan is pending
(see [Scope of the gate](#scope-of-the-gate)).

**Changes after approval are not blocked, only marked.** `update_plan` on an approved plan keeps
`open_task_window` working for every task, and additionally marks each one's `review_mark`: `"new"`
for a task id the plan did not have before, `"changed"` for one whose title, role, parent
assignment, dependencies, write targets or instruction now differs, and no mark for one that is
otherwise the same as it was. A plan with any marked task reports `unseen_changes: true` in
`list_plans`, which the GUI shows as a sidebar notice; showing the plan on the Board page
(`mark_plan_seen`) clears every mark and the notice together, but only when the version passed
back matches the plan's current one -- a mismatch (something changed again since it was read) leaves
the marks in place and returns the plan as it currently stands, so a stale acknowledgement can never
erase a change nobody has looked at yet.

**A daemon restart does not disturb any of this**: `review`, `version` and every task's
`review_mark` are stored with the plan and survive it, the same as the plan's tasks.

### Scope of the gate

The guarantee above covers exactly one thing: **binding a plan's task to a window through
`open_task_window`**. Before a pending plan is approved, that binding does not happen. Everything
else a window can already do -- open an arbitrary window with `open_window`, hand work to one with
`send_handoff` -- sits outside the plan mechanism entirely and is not stopped by it; yagura advises
against using either as a way around a pending plan (see the notice text above and
[docs/mcp-setup.md](mcp-setup.md#error-handling)'s `plan_not_approved`) but does not prevent it. Nor
does the gate defend against a parent window that deliberately works around it, or against the same
operator rewriting the playbook or the session database directly: both already run with the
operator's own privilege, which the gate was never meant to constrain. Unsaved edits to the role
table in Settings are unrelated too -- they have their own Save action, and a plan's confirmation
only ever looks at the tasks on the Board page.

### The Board page

The Board shows one plan at a time. Its name is at the top, with how far it is ("2 of 7 done, 3 under
way"), whether you approved it, who owns it and its ticket reference below it, and a small bar with a piece for each task. Pressing the
name opens the list of plans: the ones that wait for your review first, the oldest on top, then the others, the newest on
top. A row says how many of its tasks are done, or how many it has while yagura has not read it, the plan's
ticket reference as it was given (an invisible character in it is written out), and, in words, **Needs review**,
**Changed** and **Unapplied** when they hold. A mark beside the plan's name, and on the **Board** button in the
sidebar, says how many plans need your review or, when none does, how many changed since you approved them.

**Which plan it opens on.** The one that has waited longest for your review; when none waits, the one you looked at
last, else the newest. **Open plan in the Board** in an owner window's menu opens the plan it names. While the
Board is open it stays on the plan you look at, whatever arrives: **1 other plan is waiting for your review** appears
beside the name, and pressing it opens the one that has waited longest. When the plan you look at is deleted by anyone
but you, the page says so and you choose the next one from the list or with that button.

**The three columns.** Each task is a card with its name, its state and its window.

| Column | Its tasks |
| ------ | --------- |
| **Now** | The task's window is open, or the task needs a look: it reported that it failed, or its window closed without a report. The ones whose window waits for you are on top, the longest wait first, and only they are lit; one whose window you have [seen](design.md#seen) is neither |
| **Next** | No window was opened for it yet. The cards are in the order the tasks start in, and each says what has to be done first, by the names of those tasks |
| **Done** | It reported that it succeeded. A task whose window goes on working after that is back under **Now** |

Pressing a card under **Now** goes to the task's window and closes the page; the small button beside its name opens its
details. Pressing any other card opens its details: what it starts after, its report, what it runs with and the fields to
change that, its role, the files it writes and its instruction. A card under **Next** says **Can't start with its
profile** when the profile cannot take the task's instruction at launch, and the details say what to do about it. The details are beside the columns, and over them when
the page is narrow. Each column scrolls by itself; on a narrow page, or beside the details, the columns follow one another.
However long the names in the heading are, there is room for two tasks: a heading that would take it scrolls, and on a very
low page the page does.

While a plan waits for your review, a band above the columns says so and has **Approve plan**. Tasks added or changed
after the approval open without another one (see [above](#confirming-a-plan)).

Its owner may still rewrite a plan that waits. When it is no longer what you looked at, also when it changed while the
Board was closed, the band says how many tasks changed since, and the ones added or changed are tagged **New** or
**Changed**. A tag goes when you open that task's details, and once all are gone the band says what it did before.
When a task's instruction changed, the details say so beside **Instruction**, and the tag goes once you have opened it there.
Tasks that were taken out have no card, so the band names them until you approve the plan or they are back. Counted are changes of a task's name, role,
write targets, dependencies, instruction and the assignment its owner proposes, not what you change yourself. A task that
lost an assignment you gave it, or an edit you had not applied, because its owner took it out and put it back is tagged too.
yagura remembers what you looked at until it quits.

For half a second after a plan comes up, or after it was rewritten, **Approve plan** does not act, so that a press
meant for what was there before approves nothing. The menu of windows below waits the same way.

**Change owner…** and
**Delete plan…** are in the `⋯` menu beside the progress bar. The first opens a menu of the open windows, and choosing
one hands the plan to it; the page says so when no open window owns the plan. The second asks first, and then the Board
shows the plan it would open on. With no plan the page says **No plans yet**. A plan's new and changed task marks are
cleared when it is shown: when the Board opens on it, when you choose it, or when you choose **Open plan in the Board**
in an owner window's menu.

**Reading a report or an instruction.** A report that points to an attachment has a **Full report**
button in the task's details, and a task with an instruction has an **Instruction** button. The text
takes the place of the details, and the arrow at its top goes back to them. It is shown as text, never as markup, and an attachment is read a part at a time with **Load
more**. **Copy** works once the whole text is read. If the task gets a newer report or instruction
meanwhile, the page says so and shows it when you press **Show newer**. `Esc` goes back to the details,
then closes them, then the page.

**Unapplied assignments.** What you change in a task's assignment (profile, model, effort or launch
options) stays a draft until you choose **Apply** or **Discard**. The draft is kept when you close
the page, choose a window, switch to Settings, or look at another plan. The task's card and the plan's row in the list
say **Unapplied**, and the
**Board** button in the sidebar shows a dot and reads "unapplied changes" to a screen reader. It ends when it is applied or discarded, when it
reads the same as the plan's value again, when **Reset to default** succeeds for that task, when its
task or plan is gone, and when the app quits. **While a plan has any draft, Approve plan does not
act and says why**: the plan is approved only with the assignments you can see on it.

## Who can read what

A window can read a plan when it is the plan's owner or when it was opened for one of the plan's
tasks. To any other window the plan does not exist: `get_plan` answers `plan_not_found` -- exactly
what an unknown plan id gets -- and `list_plans` leaves it out. The GUI reads every plan.

The owner and the GUI see every task whole. A task's window sees the other tasks without their
`instruction`, `instruction_attachment_id` and `report` (see
[docs/mcp-setup.md](mcp-setup.md#get_plan)); it still sees how the plan is laid out. A task that
needs an earlier task's result gets it from the owner, who points to its attachment.

## When a window counts as alive

A window is alive when it has not been closed and its child process has not exited. A window that
was closed, or whose process exited on its own, is not alive even though it may still appear in the
window list for a while.

The daemon decides every permission above from its own window registry at the moment of the
request. The plan itself records only window ids, never whether those windows are alive; the GUI's
Board page works out which owner and task windows are alive -- and which windows it can offer when
choosing a new owner -- from its own window list. That list is refreshed periodically, so the page
can lag behind a window closing for a moment, but that never changes what the daemon allows.

A task whose window is still alive cannot be opened again (`invalid_state`). Once that window is
closed or its process exits, opening the task again starts a fresh window and replaces the link.

## Task instructions

A task can carry an `instruction`: the request the parent has for the window opened for that task,
in as many lines as it needs. It can also, or instead, carry an `instruction_attachment_id`: a
longer text left with [write_attachment](mcp-setup.md#write_attachment), which the window reads
with `read_attachment`. What this section says of a task with an instruction holds for a task with
either. yagura never hands the request itself to that window.
It stores it with the task, starts the window with a short fixed notice as its first request, and
the window reads the request back with `get_plan`. This is how a parent hands a window a long request
that stays readable for as long as the plan lasts: a `send_message` text is bounded by what one answer
of the window's doors carries, and by 2048 bytes when it is held for an approver (see
[docs/mcp-setup.md](mcp-setup.md#send_message)), and once handed over it is gone from yagura.

- **The instruction is set with `create_plan` and `update_plan`**, and shown by `get_plan` (the
  task's `instruction`). `update_plan` always replaces it with the value the new task list gives,
  so leaving it out of a kept task clears it. It is kept across a daemon restart, like the rest of
  the task.
- **It is 1 to 16384 bytes** (`TASK_INSTRUCTION_MAX_BYTES`). Newlines and tabs are allowed; any other
  control character, and any character that could reorder or hide text, is rejected as
  `invalid_argument`. `yagura-mcp` converts `\r\n` and lone `\r` line endings to `\n` before sending
  it.
- **A task with an instruction needs a profile that can be handed a request at launch.** When the
  resolved assignment's profile declares no `launch_prompt` in its `[delivery]` table (see
  [profiles/README.md](../profiles/README.md#delivery)), `open_task_window` is refused as
  `no_composer` before any child is started, and the task is not bound. When the profile's program
  is a Windows `.cmd` / `.bat` file, through which the notice cannot pass unchanged, it is refused as
  `unsupported`. A task with no instruction still opens under any profile, since nothing needs to be
  handed over. See [docs/mcp-setup.md](mcp-setup.md#error-handling).
- **Otherwise, `open_task_window` replies at once and leaves the notice to the daemon.** For a task
  with an instruction, it opens the window, binds it to the task and replies, without waiting for the
  window. The window is started with this line as the CLI's first request:

  ```
  [yagura task] Task <task_id> of plan <plan_id> is assigned to this window. Call get_plan with plan_id "<plan_id>" and task_id "<task_id>" to read its instruction.
  ```

  When the task has a role, the notice ends with one more sentence, ` Its role is <role>; read it
  with get_role.` Only the plan id, the task id and the role name vary; nothing from the instruction
  appears in the notice.
- **The window reads its request with `get_plan`, narrowed by `task_id`.** A task window can read
  its own plan (see [Who can read what](#who-can-read-what)); passing `task_id` keeps the reply to
  its own task, so it does not also receive every other task's instruction.
- **The chat announcement does not compete with the notice.** When the window also gets the chat
  intro (the playbook's `[chat].intro`, see
  [docs/mcp-setup.md](mcp-setup.md#playbooks-approval-and-limits)), the CLI reads it from its
  start-up hook, while the notice is its first request.
- **The notice does not depend on the connection that called `open_task_window`**, which may close
  at any time: it is part of how the window is started.
- **`get_plan` shows where the notice stands**, as the task's `instruction_notice`, an object of
  `state` and `at`:
  - `pending` -- the notice has not been handed over yet; `at` is `null`.
  - `delivered` -- the window was started with the notice; `at` is when, in Unix epoch seconds. It
    says the CLI was given the line, not that the window acted on it.
  - `window_closed` -- the window exited or was closed, or the daemon restarted, before the notice
    was handed over; `at` is when that was recorded, in Unix epoch seconds.

  `instruction_notice` is left out for a task with no instruction and for one whose window has
  never been opened. Opening the task's window again starts it over at `pending`.
- **The window is not closed when the notice does not arrive.** Whatever `instruction_notice`
  says, the window stays open and bound to its task. The instruction stays readable with
  `get_plan`; to prompt the window, send it a short `send_message` telling it to call `get_plan`
  (which goes through the approval gate like any other `send_message`).
- **Changing an instruction does not notify a window already open for the task.** yagura has no
  separate path for handing an open window a second multi-line request: change the instruction with
  `update_plan`, then prompt the window with a short `send_message` to read it again, or open the
  task's window again once the old one has closed.

Instructions are kept in the session store in plain text; do not put secrets in them.

## Task reports

A window opened for a task reports how its work ended with `send_report`: an outcome
(`succeeded` or `failed`), a one-line summary and, optionally, the `attachment_id` of a longer
result (see [docs/mcp-setup.md](mcp-setup.md#write_attachment)). yagura does not decide on its own whether a task is finished; the task's report is the
only record of that, and it is only as reliable as the window that wrote it.

- **The report is recorded against the task in the ledger** and shown by `get_plan` (the task's
  `report`) and on the GUI's Plans board. A later report from the same window replaces the earlier
  one.
- **It is also handed to the plan's owner window**, which collects it with `wait_for_report`. When
  the owner is not waiting, the daemon hands the owner's CLI a one-line notice. The owner is told the same way when a task's window keeps waiting for approval or exits without a report (see [the window notice](mcp-setup.md#window-notice)). When the plan has no live owner, the report is still recorded. See
  [docs/mcp-setup.md](mcp-setup.md#send_report) for the delivery rules and limits.
- **Opening the task's window again clears its report**: `open_task_window` on a task starts a new
  attempt, so the previous attempt's report no longer describes the task. Dropping the task with
  `update_plan`, or deleting the plan, removes the report with it. A task kept by `update_plan`
  keeps its report.
- **A daemon restart keeps every report.** A task that was reported done stays reported done,
  whether or not its window is found again.
- **Only the window the task is currently bound to can report on it.** Once the task has been
  opened again in another window, dropped by `update_plan`, or its plan deleted, a report from the
  old window is refused (`invalid_state`) and is neither recorded nor delivered, so an earlier
  attempt's outcome can never be taken for the current one.

Reports are kept in the session store in plain text; do not put secrets in them.

## Plans that nobody owns

yagura never deletes a plan by itself and keeps no expiry date. A plan whose owner is gone stays in
the ledger until the operator deletes it or hands it to another window. Which plans are still worth
keeping is the operator's call.

## The role table: `roles.toml`

`roles.toml` maps a role name to a launch profile and, optionally, a model and an effort:

```toml
schema = 1
default_role = "light"

[[role]]
name = "heavy"
profile = "claude-code"
model = "strong"
effort = "high"

[[role]]
name = "light"
profile = "codex-cli"
```

- `schema` must be `1`. Unknown keys are rejected.
- `name` uses the same rule as a task id: 1 to 64 bytes of lowercase ASCII letters, digits, `-` and
  `_`. Names must be unique within the table. Because the name is also the file name of the role's
  prompt, a name that opens a Windows device (`con`, `prn`, `aux`, `nul`, `com0` to `com9`, `lpt0`
  to `lpt9`) is refused on every operating system, so a `roles.toml` reads the same everywhere. A
  row with such a name makes the whole table unusable, like any other invalid row.
- `model` and `effort` follow the launch option value rule (see
  [docs/mcp-setup.md](mcp-setup.md#error-handling)). When `model` names one of the profile's
  aliases (such as `strong` above), the model it stands for is the alias's value in that profile,
  which **Model aliases** in the profile's details under Settings > Profiles changes without
  touching this table (see
  [profiles/README.md](../profiles/README.md#editing-aliases-in-the-gui)).
- `default_role` (optional) names the row a task falls back to when it names no role at all, or
  names one this table has no row for -- see [Assignments](#assignments) for where it sits in the
  resolution order. Naming a row the table does not have is rejected the same way an invalid row is,
  on both read and save, so the table is either fully consistent or fully unusable; it is never
  silently dropped.
- A single invalid row, or a `default_role` naming no row in the table, makes the whole table
  unusable rather than being skipped. While the table is unusable, `list_roles` and `get_role`
  answer `invalid_state`, an `open_window` with a `role` is refused the same way, plans still load but carry a `roles_warning`, and no task's assignment comes from
  a role or from the default.
- A profile the user has switched off (see
  [profiles/README.md](../profiles/README.md#disabling-a-profile)) still counts as existing for the
  save check below: a role naming a disabled profile saves and loads exactly like any other row, and
  only opening a window through it is refused, as `profile_disabled`
  ([docs/mcp-setup.md](mcp-setup.md#open_task_window)). Opening a window through a role whose
  profile has since been removed is refused as `profile_not_found`, and one whose profile
  [`list_profiles`](mcp-setup.md#list_profiles) reports with `available: false` is refused as
  `profile_unavailable`, the same as naming that profile directly.

The daemon finds the file in this order:

1. The `--roles <path>` command-line option.
2. The `YAGURA_ROLES` environment variable. An empty value counts as unset.
3. `roles.toml` in the config root (see [docs/instances.md](instances.md)).

yagura does **not** create `roles.toml` on first run and ships no default roles. A missing file
reads as an empty table. The operator creates the first roles from Settings > Roles in the GUI;
an edit there is kept until it is saved or discarded, even when Settings is closed (see
[Unsaved Changes in Settings](keymap.md#unsaved-changes-in-settings)). Saving writes the file at the
resolved location, and is refused (`unsupported`) when no
location could be resolved at all. Saving checks that every row's profile exists; reading does not,
so a table keeps working after one of the profiles it names is removed (a task resolving to that
profile is then refused when its window is opened).

## Role prompts

A role can carry a prompt: what done means for that role and how to check it, in the operator's own
words. yagura does not read it for meaning. It stores the text, hands it to a window that has the
role, and answers [`get_role`](mcp-setup.md#get_role) with it. A prompt cannot forbid anything: use
a plan's write targets and the CLI's own permissions for that.

### The prompt file

- The prompt of the role `<name>` is the file `roles/<name>.md`, in the folder that holds
  `roles.toml` (the file the daemon resolved, including through `--roles` and `YAGURA_ROLES`). A
  file is read only for a name the table has a row for; `roles/<name>.md` of a name with no row is
  never read.
- The text is UTF-8, 1 to 16384 bytes once a leading byte-order mark is taken off and `\r\n` and a
  lone `\r` are turned into `\n`. Newlines and tabs are allowed; any other control character, and
  any character that could reorder or hide text, is refused (the rule of a task's instruction). A
  file larger than 65536 bytes is not read at all.
- It is written from Settings > Roles (**Edit** in the row of the role, then **Prompt**, folded until you open
  it) and read again every time it is needed, so a file you change by hand takes effect for the
  next window's start-up text and the next `get_role`. Saving from Settings is an approver's
  request; no MCP tool writes a prompt.
- A role's prompt is in one of four states, shown by Settings and by
  [`list_roles`](mcp-setup.md#list_roles): **absent** (no file; not an error), **present** (with its
  size in bytes), **unreadable** with one reason, never the text or any part of it, or **waiting**
  (see below):

  | Reason | The file |
  |---|---|
  | `io` | could not be opened or read (a folder in its place, no permission, held open by another program); an `io` that is only momentary is read fresh next time |
  | `too_large` | is larger than 65536 bytes, or holds more than 16384 bytes of text after the changes above |
  | `not_utf8` | is not valid UTF-8 |
  | `empty` | holds no text once a byte-order mark is taken off |
  | `forbidden_char` | holds a character a prompt cannot hold |

  An unreadable prompt is never cut or guessed at: the window gets no text of it, only the line
  that tells it to call `get_role`, and `get_role` answers `invalid_state` naming the reason.
- A prompt is **waiting** when its text is in `roles/removed/` and an unfinished save of the role
  table has not yet moved it to this name's place (see
  [Renaming and removing roles](#renaming-and-removing-roles)). The place itself is not read, so
  `get_role` answers `null` for the role and a window opened meanwhile is told its name without the
  text. The text is not lost; the next request that reads or saves the roles moves it, once whatever
  stopped the move (usually another program holding the file open) is gone.
- **Settings saves a prompt only over the text it showed you.** The save carries the text the field
  held when you opened it (nothing, if there was no file). If the place now holds exactly that text,
  or nothing, the save replaces it, or deletes it when you emptied the field. If it holds anything
  else -- a text changed by hand after you opened the field, a file that could not be read, a folder
  -- the daemon first moves that file to `roles/removed/` (the file is put back if the write then
  fails), then writes your text, and Settings says the earlier text was moved aside. Nothing is
  overwritten unseen. Deleting by emptying the field is the only way yagura deletes a prompt file,
  and only over the text you saw.
  - So a file you change by hand takes effect at once, but a save from Settings over it, from a
    field opened before the change, leaves your version in `roles/removed/` rather than replacing it.
  - The guarantee is about the text the daemon compared. A program outside the daemon that writes
    the file in the instant between the comparison and the replacement is not covered, and its text
    is replaced without being set aside.

### How a window gets its role

Which role a window has is decided each time it is asked, in this order:

1. A window opened with a `role` (the New window dialog, or `open_window`'s `role`) has that role.
   If the row has since been removed, the window has no role; it never falls to `default_role`.
2. A window opened for a plan task has the task's role, else `default_role`, for as long as the
   task is still bound to the window. Changing the plan or `roles.toml` afterwards changes what the
   window's next `get_role` and next door say.
3. Any other window has none, and `get_role` without a name answers `invalid_argument`.

A window with a role is told so when its CLI starts, and reads the rest itself:

| CLI | How the window is told |
|---|---|
| Claude Code, Codex CLI, GitHub Copilot CLI, Muse Code | The session-start door prints the role's section ahead of the room's introduction: `[yagura role] <name>: read it again any time with get_role.` and the prompt, on the next line. |
| Grok Build | It has no start-up door. The launch's `--rules` argument carries one line, `[yagura role] <name>: read it with get_role.`, then the introduction. The prompt itself is never put on a command line; the window reads it with `get_role`. |

- **Over the limit, or no text to give:** when the role's section and the introduction together
  would not fit one answer of the profile's `[delivery] max_bytes` (10,000 for the bundled CLIs),
  or the role has no prompt, or its prompt is unreadable, the door prints only the line
  `[yagura role] <name>: read it with get_role.` The prompt is never cut to fit. The line comes
  first and is never the part that is shortened when the introduction alone is too long.
- **When the role cannot be found out** (`roles.toml` or the plan store cannot be read), the section
  is the single line `[yagura role] your role could not be read just now: call get_role.` The
  introduction and anything waiting arrive as usual, and the daemon logs one warning.
- **The task notice names the role:** `[yagura task] Task <task_id> of plan <plan_id> is assigned
  to this window. Call get_plan with plan_id "<plan_id>" and task_id "<task_id>" to read its
  instruction. Its role is <name>; read it with get_role.` The last sentence is added when the
  task has a role, and does not depend on the prompt file.
- **After the CLI compacts its conversation**, a CLI that runs its session-start door again hands
  the section over again; for the others the role survives only through the CLI's own summary, or
  the window reads it again with `get_role`. What each CLI was measured to do is in
  [`scripts/cli-probe/RESULTS.md`](../scripts/cli-probe/RESULTS.md).
- **Reading the role needs yagura's MCP server.** `get_role` is one of its tools, so a window can
  read its role only if its CLI was given the server. See [Limits](#limits).

### Choosing a role when opening a window

The New window dialog has a **Role** choice under **More options** (shown when `roles.toml` has rows and was read; when it
cannot be read, the dialog hides the choice and says so), and
[`open_window`](mcp-setup.md#opening-a-window-with-a-role) takes `role`. With a role alone, the
window opens with that row's profile, model and effort. With a role and a `profile`, the profile,
model and effort you give are used whole and the role only sets the prompt, the way a higher
assignment is taken whole under [Assignments](#assignments). `model` or `effort` with a role but no
profile, and a role with `command`, are refused. The approval shows `role: <name>`. The role is
kept with the window: it survives a daemon restart, and Reopen windows opens the window again with
it (refused if the row is gone by then).

### Renaming and removing roles

- **Renaming a role takes its prompt with it.** Settings sends the old and the new name with the
  save, and the file moves to the new name.
- **Removing a role does not delete its prompt.** A save moves the file of every name it touches
  that is not a row that kept its name -- a removed row, the old name of a renamed row, a name a
  new row is about to take -- to `roles/removed/<name>-<UTC YYYYMMDD-HHMMSS>.md` (`-2`, `-3` and so
  on when that name is taken). A file there is never read and belongs to no row; move it back by
  hand if you want it. A new row therefore always starts without a prompt, and adding a row named
  like an old one never brings the old text back.
- **A file you place by hand is moved aside too if its name has no row when you add the row.** Add
  the row first, save, then put the file at `roles/<name>.md`.
- **Saving the table is all or nothing up to one point, and goes only forward after it.** The point
  is the moment the new `roles.toml` has been written.
  - A step that fails **before** it is undone: the daemon puts the table and the files back and
    answers `the role table was not saved`, and nothing has changed. If a file could not be put
    back as well, the answer says so (`the role table was not saved; some prompt files could not be
    put back and are in roles/removed/`) and the file is in `roles/removed/`.
  - A step that fails **after** it is not undone: the table is saved and the answer says so. A
    prompt that could not be moved to its new name is in `roles/removed/` and its row reads
    **waiting** (see [Role prompts](#role-prompts)); the text is not lost.
- **A save that stops half way is finished by the next request that uses the role files.** While a
  save moves files, the daemon keeps a record of it at `roles/.save-in-progress.json`. If the save
  stops meanwhile (the daemon ends, or a move fails after the point above), the next request that
  reads or saves the roles -- `list_roles`, `get_role`, Settings > Roles, saving the roles, or
  opening a window that has a role -- finishes the save (or undoes it, if it stopped before the
  point) and removes the record. Nothing waits for the daemon to be started again.
  - A request that reads while another request is writing the roles does not wait for it and does
    not settle the save itself, so for that moment it may read a prompt as absent or waiting that
    the writer is about to put in place. The next request reads it as it is.
  - A record it cannot trust -- unreadable, too large, of another version, a special file such as a pipe, or
    naming something a save could not have -- is removed without moving any file, and a warning
    says so.
  - While an earlier save cannot be finished, a new save of the role table from Settings is refused
    with `an earlier save of the roles is not finished; the daemon log names the files`; reading
    the roles still works, and saving one role's prompt is not refused (the rule in
    [Role prompts](#role-prompts) keeps it safe).
  - **To solve a record that stays:** the daemon log names the record and each file it could not
    move. A record stays only when the record itself cannot be read (an I/O error, such as another
    program holding it), the table cannot be read, a move fails (the usual cause is a program
    holding a prompt file open, or a folder you cannot write), the record cannot be marked as
    committed once the table is written (a record you cannot write to, such as a full disk), or
    the record cannot be deleted.
    When the cause is gone, the next request that uses the role files finishes the save. To go on
    sooner, delete the record file: no file moves, and nothing is lost (a text left in
    `roles/removed/` can be moved back by hand; a row whose text is there reads as having no
    prompt). If the record's place holds a folder rather than a file, the daemon does not delete
    it; delete it by hand.
- Every file is either in its place or in `roles/removed/`: a save never overwrites one, and when it
  stops half way nothing is lost.

## Limits

| Limit | Value |
|---|---|
| Plans held by the daemon | 64 |
| Plans owned by one window (checked when it creates a plan) | 16 |
| Tasks in one plan | 256 |
| Dependencies of one task | 255 (one fewer than the task limit) |
| Write targets of one task | 64 |
| Length of one write target | 512 bytes |
| Task instruction | 1 to 16384 bytes; newlines and tabs allowed, no other control characters and no characters that could reorder or hide text |
| Attachments, including a task's instruction attachment | `[limits]` keys, see [docs/mcp-setup.md](mcp-setup.md#playbooks-approval-and-limits) |
| Rows in `roles.toml` | 64 |
| Role prompt | 1 to 16384 bytes of text after normalization (a file over 65536 bytes is not read) |
| Plan and task titles | the window name rule: 1 to 128 bytes, no forbidden characters |
| Task ids and role names | 1 to 64 bytes of `a`-`z`, `0`-`9`, `-`, `_`; a role name is not a Windows device name |

**What a role's prompt does and does not reach.**

- A window reads its role through yagura's MCP server, with `get_role`. A start-up line only tells
  it that it has a role and what to call. A window opened from a profile that declares no way to
  hand its CLI yagura's MCP bridge on this operating system (`takes_role` is `false` in
  [`list_profiles`](mcp-setup.md#list_profiles)) cannot be opened with a role: yagura cannot
  promise the role reaches it. Plain shells and a profile of yours that has no `[mcp]` table and no
  registration that passes the bridge are such profiles.
- A profile that gets the bridge only through a registration (in the bundled set `grok-build`,
  `wsl-grok-build` and, on Windows, `muse-code`) opens with a role whether or not you have
  registered yagura with that CLI. Until you do (Settings > Integrations), the window is told its
  role but cannot read it: a CLI that has no registration has none of yagura's tools at all.
- A task's window is not refused when its row's profile declares no way to hand its CLI the
  bridge, since a task's assignment already works that way. It opens as before; its prompt reaches
  it only if the profile has a start-up door that prints it, and the window cannot call `get_role`.
  Settings > Roles says so beside such a row.
- Compaction: Claude Code (2.1.337) and Codex CLI (0.174.0) run their session-start door again
  after compaction, so the role is handed over again. GitHub Copilot CLI (1.0.121) does not: its
  start hook ran once, and the role reached the model afterwards only through the summary the CLI
  wrote. Muse Code (1.4.25) answered with the role after compaction, but the run does not tell
  whether the door ran again or the summary kept it. Grok Build's `--rules` line survives
  compaction (it is part of the system prompt) and the window reads the prompt again with
  `get_role`. For Copilot CLI and Muse Code, go back to this paragraph when a release documents a
  hook that runs after compaction, or a measurement in
  [`RESULTS.md`](../scripts/cli-probe/RESULTS.md) shows the role missing after it.

There is no separate limit on dependencies: a task can depend on every other task in the plan and
no more, since a task may not depend on itself or name the same dependency twice. The per-window
plan limit counts every plan the window currently owns, including plans the operator handed to it,
but is only checked when the window creates a plan; the operator can always hand a plan to a
window. Reaching either plan limit refuses creation with `resource_exhausted`.

## Using the ledger from a parent window

- Call `list_roles` first to see which role names the operator has defined (and which have a
  prompt), and put `role` on a task when one fits; a window opened with `open_window`'s `role`
  reads its own prompt with `get_role`; add `profile` (and `model` / `effort`) only when the task needs something the
  roles do not cover. The operator can override either from the GUI.
- Split work so tasks that write the same file depend on one another. If `create_plan` reports a
  write conflict, either add the missing dependency or move the shared file into one task.
- Open a task's window with `open_task_window` once the tasks it depends on are done. The waves
  only say what may run side by side; whether a task is done is what its report says (see
  [Task reports](#task-reports)). The window is named after the task's title unless you pass
  `name`.
- Call `wait_for_report` to collect the reports of the task windows you opened, and whenever the
  `[yagura report]` notice reaches your CLI. A `[yagura window]` notice, or an entry in
  `window_events`, names a task window that waits for approval, which only the user can give, or
  that exited without a report.
- Put a long request in the task's `instruction` rather than sending it with `send_message`, and
  check the task's `instruction_notice` in `get_plan` to see whether the
  window has been told about it (see [Task instructions](#task-instructions)).
- To hand one task's result to a later task, put the report's `attachment_id` in that task's
  `instruction_attachment_id`.
- Use `get_plan` to read the current assignments before opening a window: the operator may have
  changed them since the plan was created.
- Delete a plan with `delete_plan` when it is finished, so it does not count toward the limits.
