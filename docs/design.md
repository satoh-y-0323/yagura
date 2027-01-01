# Design Guide

How yagura looks, and the rules that keep it that way. Read it before you add a color, a size or a
moving part to the GUI.

yagura is a watchtower: agents work in many windows, and a lamp is lit when one of them needs you. It
goes out when you have [seen](#seen) one that can wait.
The screen is otherwise calm, so that a lit lamp is the first thing you see.

## Where the Values Live

| What | Where |
| ---- | ----- |
| The colors of the built-in themes (the 29 keys a theme file has) | `crates/yagura-protocol/built-in-palettes.json` |
| Every other color, derived from those keys | `gui/src/theme/derive-tokens.ts` |
| Text sizes, spacing, radii, lines and durations | `gui/src/styles/tokens.css` |
| Buttons, fields and selects | `gui/src/styles/components.css` |
| The switch, the menu, the status mark | `SettingsSwitch.svelte`, `PopupMenu.svelte`, `StatusBadge.svelte` in `gui/src/components/` |
| The frame of every dialog, the form for a new window, the search | `ModalDialog.svelte`, `AddWindowDialog.svelte`, `CommandPicker.svelte` in `gui/src/components/` |
| The first screen, its form and the watchtower | `FirstScreen.svelte`, `StartForm.svelte`, `Watchtower.svelte` in `gui/src/components/`; when the lamp is lit: `gui/src/shell/WorkArea.svelte` |
| The choice of CLI and folder, on the first screen and in the form for a new window | `gui/src/components/LaunchChoice.svelte` |
| The header of a window | `gui/src/components/WindowHeader.svelte` |
| The band and the card that ask for permission | `gui/src/components/ApprovalDialog.svelte`, and `ApprovalEnded.svelte` for one that is over; where the card is drawn: `gui/src/session/approval-card-place.ts` |
| The map of every window, and one window on it | `gui/src/shell/MapPage.svelte`, `gui/src/components/MapTile.svelte` |
| The Board, one task on it, and its details | `BoardPage.svelte`, `PlanBoard.svelte`, `TaskCard.svelte`, `TaskDetail.svelte` in `gui/src/components/`; the column of a task: `gui/src/plans/task-stages.ts` |
| The Settings page and its sections | `SettingsPage.svelte` and the component of each section in `gui/src/components/`; the look of a row: the `settings-` classes in `gui/src/styles/components.css`; the order of the sections: `gui/src/settings/settings-sections.ts` |
| The sample of a theme | `gui/src/components/ThemeSample.svelte` |
| The Chat, who takes part, and its messages | `ChatDrawer.svelte`, `ChatParticipants.svelte`, `ChatMessageList.svelte` in `gui/src/components/`; what is formatted in a message: `gui/src/chat/message-format.ts`; what makes a group: `gui/src/chat/message-groups.ts` |
| The icon and the look of each window status | `gui/src/status-presentation.ts` |

A component names a token and never writes a color, a text size, a radius or a duration of its own.
`npm run lint` refuses one that does.

## Rules

1. **Amber means it is your turn, and nothing else.** A window waits for your permission or your
   answer, a request waits for your decision, a plan waits for your review. A warning, a failed setting,
   an unsaved change or a window waiting for another window is not amber: an icon and words say it. The one
   exception is the lamp in the sample of a theme, which is a picture of one. A window you have
   [seen](#seen) and put off is no longer amber either.
2. **Red means it cannot be undone.** Closing a window, deleting something. The one exception is the
   message of a failure and the frame of the field it is about: red text or a red line, never a filled red area.
   The words **Cannot be undone** in [Settings](#the-settings) are red text as well.
3. **Never color alone.** A status always has an icon with its own shape, and a word or a name that a
   screen reader reads.
4. **Two strengths of text.** Text is either the ordinary color or the quiet one. There is no third,
   fainter one.
5. **Things move only when something changed, and nothing repeats.** No spinning, pulsing or shimmering.
   With the system's reduced motion setting, everything changes at once without moving.
6. **Shadows belong to what lies on top**: dialogs, menus and other overlays. A card or a window in the page
   has none. The only other glow is that of a strongly lit lamp. Backgrounds are never blurred.
7. **Everything works from the keyboard**, and the focused control has a 3px frame, 2px away from it.
8. **Only the system's own fonts.** Nothing is bundled or downloaded.

### How Bright the Lamp Is

The longer you are waited for, the brighter the lamp.

| Waiting | The lamp |
| ------- | -------- |
| Less than 4 minutes | Outline only |
| From 4 minutes | Weak lamp |
| From 10 minutes | Strong lamp, with a glow |

From six waiting windows on, the three that have waited longest are cards and each of the others is one line.
The windows you have [seen](#seen) have no lamp and are not counted here.
Only a permission that yagura itself asks for can be answered on a card; what an agent's CLI asks is
answered in its window.

The list of windows on the left, the header of a window, the map, the search and the Board tell these levels
apart. A message in the Chat is on the weak lamp however long it waits.

### Seen

A window whose turn ended, and which you looked at and left for later, still waits for you, but it must not hide the
one that has just ended or the one that is held up. So its lamp goes out and it moves down to **Seen**.

- **A window that waits for input is seen once you go on from it** to another window or to a page (See all, the
  Board, Settings), after it was the current window while yagura was in front. While you look at it, nothing about it
  changes. A window that was the current one only while you were in another application is not seen, and neither is the
  one that yagura shows as it comes to the front, until you have moved the pointer, turned the wheel, pressed a key
  or pressed a second time there: a click on another window's row or on a notification can bring yagura forward and go
  on from it at once.
- **A window that waits for an approval or an answer is never seen.** It cannot go on without you, so its lamp stays lit
  and it is counted, however often you look at it.
- **A window that goes on and waits for you again is to be seen again.** So is every window that waits when the GUI is
  opened anew, as nothing of this is saved. A connection to the daemon that comes back changes nothing while the wait
  is the same one; after the daemon itself was started anew nothing tells, and all are to be seen again. A status that is
  unknown for a while does not end a wait.
- A seen window has no lamp anywhere, and the numbers that say how many wait leave it out: in the list, in the strip, on
  the map, on the Board, in the window title and on the Dock. **Next** goes to it only when no other window waits. The
  notifications of the system come as if there were no such thing.

One place decides which windows are seen, `gui/src/session/seen-windows.ts`; everything that lights a lamp or counts
asks `callsYou` in `gui/src/status-tone.ts`.

### The First Screen

What the work area shows in place of a window is one column on the left, never a centred one. From top to bottom:

1. The one sentence, "When a light comes on, it is your turn.", and under it what yagura is for.
2. The offer to reopen the windows of the last session, when there is one: how many, since when if that is known, and
   **Choose windows…**.
3. The CLI and the folder, the same parts as in the form for a new window. The command stands under the CLI only while
   **Custom command** is chosen. A CLI that cannot be used says so beside its name.
4. **Open window**, the one main button, and **More options…**, which opens the form for a new window on what is chosen
   here. Beside it stands what is set in that form, so nothing is sent unseen.
5. The main keys.

| The work area shows | The sentence | In the column | The lamp |
| ------------------- | ------------ | ------------- | -------- |
| No window, and one can be opened | Yes | All of the above | Lit |
| The daemon is still being connected to | Yes | That it is connecting, once that has taken a second | Off |
| The daemon cannot be used | No | The mark of a failure, what is wrong, what to do, and **Retry** where that can help | Off |
| The last window ended | No | Which window ended, how, and what to do next | Off |

- **The watchtower is the mark of yagura**, large and faint at the bottom right. Its lamp is lit only while it is your turn
  to open a window, as amber means everywhere else.
- **The watchtower is ground, not content.** Nothing reads it out and nothing can be pressed on it. It takes only what is
  free beside the column, gets smaller with it, and is left out where that is too narrow. Text on its light keeps the
  contrast it has on the plain ground.
- **The screen takes no focus when it comes up**, so a key that was meant for something else opens no window.
- **A window that could not be opened says why under the field it is about**, and the focus goes there. A reason about
  something under **More options** stands under the buttons, and the focus goes to **More options…**. What was entered
  stays.
- **An answer moves only a user who still waits for it.** Who has gone elsewhere since pressing **Open window** keeps the
  focus and what is in view, whether the window opens or not. A window that opened while the list of windows could not be
  read is told in a notification, and the form starts anew.
- **What was entered comes back** when a window opened elsewhere took the screen away. After a window was opened from
  here, and for what was not touched, the screen starts on the last launch.
- At 800 × 568 everything down to **Open window** is in view with three CLIs and the offer to reopen. A smaller screen
  scrolls down, never sideways. The sentence gets smaller before it breaks.

### The Sidebar

There is one column on the left. On top it says where you can go -- **Windows**, **Board** and **Chat** -- with
a bar under the place you are at; Chat opens beside that place, so its button is filled instead. The list of
windows is below, and at the bottom are the search, the button for a new window, the notifications and
Settings. The list stays while the Board or Settings is shown, so who waits is always in view, and how many
wait is told in one place only.

A place says that something waits there with a mark of its own: an amber dot or number when it is your turn,
one in the color of the text for the rest.

In the list, from top to bottom, what you may have to do something about comes first:

1. The windows that wait for you, the longest wait first, under how many they are.
2. **Seen**: the windows that wait for you too, which you have [seen](#seen), the longest wait first. Each is one line with
   its name, its status in words and how long it has waited, without a lamp. They stay while **Needs you** is on.
3. The windows at work.
4. The windows whose status is unknown.
5. The windows with nothing to do, in quiet text. Only their names are shown, several to a line.

A part without a window has no heading. **Next** is beside the heading of the windows that wait, and beside **Seen** when
that is the first.

While a mouse or a pen is on the list, no row changes its place or its size, so what the user is about to press
stays what it is. A window that starts to wait is lit where it stands, one that you have seen goes dark there, and how
many wait is told above the list.
A window that closes leaves its row, faint, unlit and without effect, and a new one is not in the list yet. The list is
in order again once the pointer leaves it, a key is pressed or you go to another application.

A row says its name first and drops everything else before it cuts the name. In an application narrower than
900px, or 925px while Chat is open, the list becomes a strip that keeps the number of waiting windows, lit like
the longest wait, the button to the next one, and the buttons above and below the list as icons. The number, the time
and the lamp leave out the windows you have seen. The strip opens
the whole list over the windows, which keep their size.

### The Header of a Window

The header says which window you are looking at and how it is doing, and nothing else: its name, the folder
and the CLI under it, the status with how long it has lasted, **See all**, and `⋯`. The status is lit like the
window's row in the list. Everything else there is to know or to do about the window is in the `⋯` menu,
the same in Focus, in Arrange freely and on the window's row; do not add a mark or a button to the header.

In a narrow window the header drops things in this order: the word on **See all**, the folder and the CLI, the
time, the word of the status, and **See all** itself. The name, the icon of the status and `⋯` always stay.

### The Map

**See all** shows every window at once, however many there are, and is the way from one to another when you know
where it is. So nothing moves there:

- Each folder has a section, the same rooms with the same names and numbers as below the list on the left. The
  sections stand in the order their folders first had a window, and one keeps its place until its last window is
  gone. In a section the windows stand in the order they were opened. Neither a change of status nor the order you
  gave the rows of the list moves one.
- Every tile has the same height, and room for two lines of the name and two of what the window asks or does.
  With many windows the page scrolls; the tiles do not shrink until nothing can be read.
- A tile says the name, what the window asks or does in the words its row has (nothing when it has none), the
  status and how long it has lasted. A window at work is filled, one that waits for you is lit in the three
  strengths of the lamp, one you have seen is an outline in ordinary text, one whose status is unknown has a dashed
  edge, and the rest are an outline in quiet text.
  The window you came from has an edge in the color of its text.

Above the sections are how many windows there are, how many in each status, and the button back. That header is as
high as its widest counts need, whatever they are now, so it does not push the tiles down. Everything else is in the strip, which takes the place of the list while the map is shown. Do not add a button there that the strip has.

The window you leave shrinks into its tile, and the one you open grows out of it, so you see where it is. Only what
is on screen at both ends moves.

### The Board

The Board answers how far a plan is and whether it needs you, before anything else. It shows one plan; its name opens
the list of the others.

- The heading has the plan's name, whole while you are asked to approve it, how far it is in words, and one small piece for each task: filled when it is done,
  gray while it is under way, amber while it waits for you, an outline when it is still to come. Whatever is done
  seldom and cannot be undone is behind `⋯`.
- The tasks stand under **Now**, **Next** and **Done**, not by wave. A card has the task's
  name, its state and its window, and nothing else; everything there is to read or to change about a task is in its
  details on the right.
- Only a card whose window waits for you is lit, in the three strengths of the lamp, and the longest wait is on top. One
  whose window you have [seen](#seen) is unlit, stands among the others and is not counted as waiting.
- A task that failed or whose window closed stays under **Now** and says so with an icon and words, unlit: it waits for
  the plan's owner first.
- A task that cannot start yet says what it starts after by the name of that task. No id is shown.
- A plan that waits for your review has a band on the weak lamp above the columns, with the one main button of the page.
  Once it is approved a small word below the name says so. When the plan is rewritten after you looked at it, the band
  says so in the same place and the cards that changed are tagged, until you have opened them, and the instruction where
  that changed.
- A plan that is deleted while you look at it leaves its name and the word that it was deleted. Never put another plan in
  its place: you would act on that one for the first.

However many tasks there are, the heading and the names of the columns stay in view and each column scrolls by itself.
However long the names in the heading are, it takes no more than about a third of the height and scrolls beyond that, so
that there are tasks in view beside the button that approves them. On a page too low for two tasks the page scrolls. While
a plan waits for your review, names too long to stand beside the button to the other plans and the pieces take the whole
line, and those go below them.
Where three columns have no room, they follow one another in one that scrolls. A card slides to its new place when its
task moves on.

### The Chat

The Chat is for following with the eye what agents say to each other, and for seeing which of it is for you.

- What one sender writes within five minutes of the message before is one group, with the name once, on top. A message to
  somebody else (to everyone, or to you) begins a new one. The first time is always shown, the others when a message is
  pointed at or has the focus.
- No word says what kind of sender it is: you are **You** and a window is its name. An icon in quiet color stands before
  you, yagura and a caller from outside. A window never has one, whatever its name. It has the icon of its status there.
  Windows whose names differ at most in letter case, in spaces or in `-` for `_` have their id beside it, also where it
  says whom a message went to.
- A reading tool hears the kind in words: a window's message is called **Window**, its id, its name and the time. That a
  message asks you is told before any name.
- Only bullets, numbered lists, inline code and fenced code are formatted. Everything else stands as it was written: a
  link cannot be pressed and an image or HTML is text. Do not add a format that loads or runs something. Lines that start
  with `- ` next to one equally far in that starts with `+ ` are a pasted change and no list.
- Code scrolls sideways by itself, and what was written after its fence is in the box with it. A long message shows its
  start and a button for the rest.
- Only a message that asks you and that you have not answered in the room is lit, on the weak lamp, and says **asks you**.
  Your next message puts the light out, and the words stay as **asked you**. What a text says lights nothing: the daemon
  tells whom a message is to. The marks beside a name and in the line of participants are never lit.
- That a message was delivered is small text, which counts the windows from two on and sets each name apart. One that
  waits or was not delivered has a frame and says why.
- What yagura itself says is small and in the middle, whole however long it is.
- The participants are one line that ends in the number of the others, and it opens to all of them.

The place you read does not move when messages arrive or older ones leave, or when the field to write in grows. When
more arrived than Chat reads at once, it shows the newest and says on top that earlier ones are not shown. The field to
write in has three lines, grows to eight and then scrolls. The terminal beside the Chat keeps at least 400px and the
Chat 300px; where the width you chose does not fit, the Chat is drawn narrower and is back at that width when there is
room.

### The Settings

The sections start with what agents may do without you: Permissions, Notifications, Appearance, Keyboard, Profiles,
Roles, Integrations. Permissions is shown first; after that, the section you were in last. A section starts with two
sentences at most. What takes longer to say is folded below the rows, as **More about notifications** is; why
something does not work now is never folded.

Every section is made of rows without a frame, with a thin line between them. A row has on the left its name and one
line that says what the setting does, and on the right the word for its state and then its switch or its buttons.
A command, a path or an id is not that line: the line says it in words, in the same way for every row of a section, and
the command or the path is under the row across its whole width. So is what a row unfolds, and what it has to say about a
key or a value that was refused, or about why a program cannot start.
Where the page is narrower than 480px, the right side goes under the left one. Rows that belong together have a small
heading, not a frame. Only the section scrolls down, never a table or a list inside it, so there is one scroll bar.

- **A switch in Permissions that is on means that it happens without asking you**, in every row, and the word beside it
  is **Runs by itself** or **Asks you**. The line under the name says what an agent can do once it is on.
- **Cannot be undone** stands in three rows, whose switch by itself lets something happen that no later message takes
  back: a command has run (**Open a window**), a window and all it started have ended (**Close a window**), work on a plan
  has started that nobody has read (**Run a new plan without review**). It is there whether the switch is on or off, and
  is part of what a screen reader says about the switch. The other rows send a message or stop work, which another
  message can follow. A handoff is such a message; the window it may open runs by itself only while **Open a window** is
  on too.
- **What yagura is not sure of is not shown as sure.** When a switch in Permissions fails, the section reads again what is
  in force and shows that. When it cannot, then or when Settings opens, it shows no switch and says that it is not known.
- **A theme is chosen by a sample** with the list, the lamp and the terminal in the colors of that theme, your own themes
  included; System shows the light and the dark one, half each. The chosen one has a check mark and a heavier frame. The
  sample is a picture: a screen reader hears the name and the line under it, nothing of the sample.
- **A row in Integrations is closed until you open it.** The line that opens it says in short what its button does --
  how many commands it runs, and how many settings it writes to which file -- so that you see before pressing that there
  is more to read, and what kind. In the row of a registered CLI it tells what Remove runs apart from what Register
  wrote. Open, it shows the commands and the settings word for word.
  Why Register is refused, what to know before registering and the result of a change are outside of what folds.
- **A key is its own button.** Pressing it waits for the new key, and a row without a key says **Set a key…**. **Reset**
  is only in a row that was changed and **Remove** only in one that has a key. When the button you pressed goes away, the
  focus goes to the key of that row.

### Where yagura Asks for Permission

When the window you are looking at asks, yagura asks you in a band on the weak lamp between its header and its
terminal, so that you can read what led to it. All it says can be read and some of the terminal stays in view. The
band ends in a line heavier than any divider, so that nothing the terminal draws under it passes for a part of it.

Every other request, and one whose window has no room for the band, is asked on a card at the top right of the work
area, over whatever page is there. It is lit like the band and says the same: who asks, whom it is about, what would be
done, and how long until it is denied by itself. The name of who asks is always there, as the card does not stand in
that window. It lies on top, so it has a shadow.

The heading, From, To and the tool are always whole on it, however long the names are, and so are the buttons and the
time. At least four lines of a longer text are in view; the rest scrolls, and **More below** stands under it until the
end is reached. The card is placed by the height that takes. It leaves the header under it free, and the band when both
are there. Where it has no room there it gets wider, then takes the place of the band, and then the whole height of the
work area. In a window too small even for that, **Deny** works and **Allow** does not, and the card says to make the
window larger; it scrolls, and starts with the buttons.

A chat post and a handoff are shown as a person reads them: whom a post is handed to and the message, or what is
opened, the reference, the folder a relative one starts from, the note and the attachment, each under a heading of its
own. A line at the side marks what would be sent or opened, so nothing in it passes for a heading. **All that is
sent** opens the one line of JSON the CLI is handed, which the parts are read from, and moves neither the buttons nor
the request. When there is anything in that line that yagura does not know, it shows the line instead of the parts.

Those who ask take turns in a line, each new one at its end, so that neither one that asks often nor new ones keep the
others waiting. A request that is in view stays until it is settled, in the band as on the card.

Where the card has no room but that of the band, only the first of the two requests is asked, in its own place. The
other comes once it is answered, so a new request never takes the place of the one you are reading. The one in view
counts both in its `1 of N`; while both are in view, each counts its own.

Neither takes the focus when it comes up, so a key typed into a terminal never answers. `toggle-header-focus` goes to
**Deny**, the first request first, and once it is answered the focus is back where it was, also when you were in a
dialog or another application in between. When the request you are on moves or has to wait because the windows changed,
the focus goes to **Deny** of the one in view. `Tab` and `Shift+Tab` come in at **Deny** too. The buttons do nothing until
they have been in view in one place for half a second, counted anew when you come back to one from another
application, so that a click or a key meant for something else, or for the request before, does not answer.

A request that ends without an answer while the keyboard is on it leaves **This request is over** in its place, so that
the key meant for it does not go to the terminal. It waits for nobody, so it lies on the ground of a page and not on
the lamp: what was asked, how it ended, and one button that says where the focus goes. It is gone once that is pressed
or the focus moves elsewhere; the next request for that place waits until then, and a small line counts those that do.
While you are in another application nobody can close it, so there it gives way to a request that waits, and the focus
is on **Deny** of that one.
Where the keyboard is anywhere else, the request just goes.

### The Notification Bar

The bar at the foot of the work area holds notices, such as settings that could not be read, and is only there while it
has one. It tells no window that waits: the sidebar does, and the band or the card asks.

## Colors

The table gives the colors of the built-in themes. In a custom theme every color comes from that theme's own
keys, in the same way.

| Role | Token | Dark | Light | From the theme key |
| ---- | ----- | ---- | ----- | ------------------ |
| Ground of the app | `--bg-chrome` | `#0e121b` | `#e6eaf0` | `color-background`, and `color-surface` in a light theme |
| Ground of a terminal, a page, a dialog | `--bg-canvas` | `#121724` | `#f8fafc` | `color-background` |
| Control | `--bg-control` | `#1c2230` | `#d6dce6` | `color-surface` |
| Control, pointed at or selected | `--bg-control-strong` | `#283043` | `#c8d0dd` | `color-surface` |
| Text | `--fg-default` | `#dfe4ee` | `#1a2233` | `color-text-primary` |
| Quiet text | `--fg-muted` | `#949db0` | `#4d566b` | `color-text-secondary` |
| Divider | `--line` | `#1f2635` | `#cfd6e1` | `color-border` |
| Outline of a control | `--line-strong` | `#6a7490` | `#737d92` | `color-text-secondary` |
| Main button | `--accent` | `#dfe4ee` | `#1a2233` | `color-primary` |
| Lamp | `--lamp` | `#ffb84d` | `#ffae1a` | `color-warning` |
| Text on the lamp | `--on-lamp` | `#231500` | `#261700` | `color-warning` |
| Weak lamp | `--lamp-weak` | `#3b2c17` | `#ffe0a3` | `color-warning`, `color-background` |
| Text on the weak lamp | `--on-lamp-weak` | `#ffd18a` | `#4d3100` | `color-warning` |
| Edge of the weak lamp | `--lamp-weak-line` | `#8f6a31` | `#a87613` | `color-warning` |
| Cannot be undone | `--danger` | `#ff8f86` | `#b3261e` | `color-error` |

Text on the lamp, on the weak lamp, on the main button and on a red button keeps a contrast of at least 4.5:1
whatever colors a theme sets: when the derived color is too close to what is behind it, it is moved toward black or
white until it can be read. The outline of a control and the edge of the weak lamp aim at 3:1 in the same way.
`gui/src/theme/derive-tokens.test.ts` checks this over a grid of colors.

## Sizes

| What | Values |
| ---- | ------ |
| Text | 12, 13, 14.5, 17 and 20px. 44px for the one sentence of the first screen, which is smaller on a narrow one, down to 20px |
| Line height | 1.5, 1.65 for text that runs on for several lines, and 1.2 for the sentence of the first screen |
| Spacing | 4, 8, 12, 16, 24 and 40px |
| Radius | 6px for a control, 9px for a card, 12px for a window or a dialog |
| Motion | 0.12s for a change of color, 0.32s for a change of place |

## Controls

- **Buttons** come in four kinds: main, ordinary, plain and red. A view has one main button at most. The main
  button has the color of the text, not amber.
- **Fields and selects** share one frame, drawn in the outline color so that it can be seen on every ground.
- **A switch** shows its state by the side its knob is on as well as by its fill.
- **A menu** marks the row that is pointed at or has the focus with the same fill as a selected control.
  A row that cannot be chosen is in quiet text, not faded.
- **A status mark** has three looks: a lit lamp when it is your turn, ordinary text while the window works, quiet
  text for the rest.

## Dialogs, Menus and the Search

- **Every dialog has the same frame**: a title, a close button in the top right corner, what it is about, and its
  buttons at the bottom, the main one last. The title and the buttons stay in view when the middle scrolls. `Esc`
  closes each of them. The search has its field in place of the title.
- **What cannot be undone asks first**, and the focus starts on the button that leaves things as they are.
- **What closes gives the focus back** to where it was opened from; when that is gone, to the window you are at.
- **The form for a new window asks for a CLI and a folder.** Everything else has a default and is under **More
  options**, which says beside it what in it is not at its default, so nothing is sent unseen. Put a new choice there,
  not beside the two.
- **Continue in another CLI shows what is handed over before anything is.** The place of the transcript is never cut
  short, and a character that could pass for a space, or for nothing, is written out. What is odd about the place, or
  why it cannot be handed over, stands right under it, not in a tooltip. The place is a stop for `Tab`, so that it is
  heard before the button and a long one can be scrolled to. No CLI is chosen at first: choosing one is choosing who
  may read the conversation. The command of the chosen profile stands under the choice, with what the
  profile adds for a window alone (`launch_only` and `launch_args`), so that an argument which skips the CLI's questions
  is seen. What yagura adds of its own and the environment variables of the profile are not shown. When the place could
  not be checked, **Check again** under the reason asks anew and leaves what was written. When the place turns out to have changed, nothing is opened, and the focus goes to the
  new one.
- **What yagura opened is not shown as received until the CLI says so.** After the button the same dialog tells
  **Not confirmed yet**, **Received** or **Not received** with its reason, and leads to the new window. While the
  window is being opened the dialog can be closed, which takes nothing back, so its button says **Close** and not
  **Cancel**. An end without a receipt is told as a notice once no dialog shows it, for each window on its own. Once the
  dialog is closed, the menu of the new window tells it under **Continues**.
- **The menu of a window is headed by its name.** Its operations come first, then its theme, then what is only told.
  An operation that cannot be used now says why in the menu; a reason of more than a few words goes under its name.
- **A row of the search is one line**: the status mark as in the list on the left, the name, what the window asks or
  does, the room and how long. Its order is that of the list, with the windows that wait for you on top and the ones you
  have [seen](#seen) below them, unlit, under the same heading **Needs you**. What a
  window or its CLI wrote is cut before the name is, and is kept apart from the words of yagura, also when it is
  read out. Rows of the same name and place show what tells them apart.

## Screens

yagura as it is, with sample programs in its windows: what they say, the projects and the times are made up.
[Retaking the Pictures](building.md#retaking-the-pictures) tells how to take them again after a change.

One window at work, three waiting:

![A window at work in the dark theme, with three waiting windows on the left, the longest wait on top and brightest](images/window-dark.png)

![The same screen in the light theme](images/window-light.png)

All windows at a glance:

![Every window as a tile grouped by folder; the three waiting ones are lit in three strengths](images/see-all.png)

The board of a plan:

![A plan's tasks in three columns; the task that waits for the user is amber](images/board.png)

The chat:

![A room open beside a window; the message that asks the user something is on the weak lamp](images/chat.png)

A request for the user's permission:

![A band over the window that asks, with what it wants to do, Deny, Allow and how long is left](images/approval.png)

Settings:

![The permissions page, a list of switches](images/permissions.png)

The first screen:

![The first screen, with one sentence, the CLI and folder to choose, and a lit lamp](images/first-window.png)
