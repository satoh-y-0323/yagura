# Keymap Guide

yagura runs its operations from the keyboard. This guide lists them with their default keys,
explains how to change a key from Settings or by editing `keymap.toml`, and says which keys yagura
refuses to bind and why.

## Default Keys

Most operations have a default key; the ones marked "—" have none until you give them one. Windows
and Linux share a table; macOS has its own. On macOS `Cmd` is the `Meta` modifier in the file (see
[Writing a Key](#writing-a-key)).

| Action id                | Operation                               | Windows / Linux     | macOS         |
| ------------------------ | --------------------------------------- | ------------------- | ------------- |
| `open-window-picker`     | Go to a window (search by name)         | `Ctrl+Shift+o`      | `Meta+p`      |
| `open-command-palette`   | Commands (search the operations)        | `Ctrl+Shift+p`      | `Shift+Meta+p` |
| `focus-next-window`      | Next window (in sidebar order)          | `Ctrl+Shift+f`      | `Shift+Meta+]` |
| `focus-previous-window`  | Previous window                         | `Ctrl+Shift+b`      | `Shift+Meta+[` |
| `focus-next-attention`   | Next window needing you                 | `Ctrl+Shift+j`      | `Shift+Meta+a` |
| `open-window-form`       | New window                              | `Ctrl+Shift+n`      | `Meta+n`      |
| `close-window`           | Close the current window                | `Ctrl+Shift+w`      | `Shift+Meta+w` |
| `interrupt-window`       | Interrupt the current window            | `Ctrl+Shift+k`      | `Meta+.`      |
| `rename-window`          | Rename the current window               | —                   | —             |
| `minimize-window`        | Minimize the current window             | `Ctrl+Shift+m`      | `Shift+Meta+m` |
| `toggle-maximize-window` | Maximize or restore the current window  | `Ctrl+Shift+Enter`  | `Shift+Meta+Enter` |
| `toggle-map`             | See all windows / back to one           | `Ctrl+Shift+g`      | `Shift+Meta+g` |
| `toggle-work-mode`       | Switch between Focus and Arrange freely | —                   | —             |
| `tile-windows`           | Tile the windows (Arrange freely only)  | —                   | —             |
| `toggle-sidebar-focus`   | Move to the sidebar / back to a window  | `Ctrl+Shift+e`      | `Shift+Meta+e` |
| `toggle-header-focus`    | Move to the window header / back to the window | `Ctrl+Shift+h` | `Shift+Meta+h` |
| `toggle-needs-you-filter` | Turn the Needs you filter on or off    | —                   | —             |
| `toggle-chat`            | Chat                                    | `Ctrl+Shift+l`      | `Shift+Meta+l` |
| `toggle-plans`           | Board                                   | `Ctrl+Shift+t`      | `Shift+Meta+t` |
| `toggle-settings`        | Settings                                | `Ctrl+Shift+s`      | `Meta+,`      |
| `toggle-notifications`   | Notifications list                      | —                   | —             |

yagura has two work views. In **Focus** (the default) the current window fills the work area and
the other windows keep running out of sight. In **Arrange freely** windows float and can be dragged,
resized, minimized and maximized. The view menu in the sidebar header switches between them, and
yagura remembers your choice. **See all** in a window's header, and **See all windows** in its menu,
open the [map](#while-the-map-is-shown), which shows every window at once in either view. In Arrange
freely a window's menu also has **Show only this window**, which goes to Focus on it. "The current
window" is the window on screen in Focus and the front window in Arrange freely. A window's menu,
under `⋯` in its header and on its row in the sidebar, has every operation on the window, and says
its ID, CLI, folder and room. A header too narrow for **See all** drops it, and never the `⋯`. The
row of an idle window has no `⋯`: a right click opens the menu there, as on every row.
`minimize-window` and `toggle-maximize-window` work only in Arrange freely, and do nothing in Focus.
With no window on screen, the operations on the current window do nothing.

Next and previous follow the order of the sidebar, top to bottom, and wrap around at both ends: the
windows that wait for you, the ones that wait but which you have [seen](design.md#seen), the ones at
work, the ones whose status is unknown and the idle ones. A window of a room you hid from the list
is visited too, and shows its room again. While the **Needs you** filter is on they follow the rows
it shows, which are the windows that wait for you, seen or not, and the ones whose status is
unknown. Next window needing you visits only the windows that wait for you: the longest wait first,
then the one after the current window. It goes to the ones under **Seen**, in the same way, only
when no other window waits.
While the card for a window that ended is shown, there is no current window: next goes where the
card's **Go to** button goes, previous goes to the window before the one that ended, and neither
wraps around.

A shortcut does nothing while a modal dialog is open or while an input method is composing text. While
a dialog is open your system does nothing with the key either, so that `Shift+Cmd+H` does not hide the
app on macOS; a key that edits the text of a field in the dialog still does.
Holding a shortcut down runs it once.

A key you hold down acts only where you pressed it. If focus moves while you hold it, for example
because a dialog or panel closed, a dialog opened or a request for your permission was answered, the
key does nothing more until you release it or press it again. The arrow keys, `Tab`, `Home`, `End`,
`PageUp` and `PageDown` keep moving focus while you hold them, but stop when a dialog opens or
closes, and never carry on into a window's program.

A held `Enter` or `Space` acts only once per press where it starts something: on a button, a
switch, a menu item, a row in the sidebar, and in a field whose `Enter` sends
(the one-line fields of New window and Rename, and `Enter` in Chat's input). Letters, `Backspace`, the arrow
keys, a line break (`Shift+Enter`) and the keys you type into a window's program repeat as before.

### Moving Between the Sidebar and a Window

`toggle-sidebar-focus` moves keyboard focus into the sidebar, onto the row of the current window
(or to the start of the sidebar when that window has no row), and moves it back to the current
window when pressed again from inside the sidebar. While the Settings page or the Board is shown, it
goes to the row of the window behind the page, moves back into the page instead of to a window, and
the page stays open.

`toggle-header-focus` moves focus onto the `⋯` of the current window's header, from where `Shift+Tab`
goes to **See all**, and back to the window's terminal when pressed again.

While yagura asks for your permission, in the band over the window or on the card at the top right of
the work area, it moves onto **Deny** there instead, whatever page is shown; `Tab` goes on to
**Allow** and to the text that would be sent, which the arrow keys scroll. When both the band and the
card are there it goes to the first request in line and to the other when pressed again; where only
one of them has room, that is the one that is there. Pressed once more, or once you have answered,
focus is back where it was; from a request that is over it goes back too. `Tab` and `Shift+Tab` from
beside the band or the card come to **Deny** first too.

In an application narrower than 900px, or 925px while Chat is open, the sidebar is a strip: how many
windows wait for you, **Next**, which goes to the next of them, a button for the list, and the
sidebar's other buttons as icons. There `toggle-sidebar-focus` opens the list over the windows
first. `Esc`, choosing a window, or moving the focus or clicking outside it closes the list.

The window list in the sidebar is a single `Tab` stop: `Tab` lands on the current window's row (or
the first row shown), the arrow keys, `Home` and `End` move between the rows and stop at the ends,
`Enter` or `Space` goes to the window, and the next `Tab` leaves the list. `Shift+F10` or the
context menu key opens the row's menu, whose **Move up** and **Move down** reorder a window within
its part of the list. The windows that wait for you, and the ones under **Seen**, stand in the order
they began to wait, and cannot be moved. Above the list are **Windows**, **Board** and **Chat**, and
at the bottom of the sidebar the search, **New window**, **Notifications** and **Settings**; each is
a `Tab` stop. Below the list, a room's button hides its working and idle windows from the list or
shows them again, and the `⋯` beside it opens the room's menu. On the divider beside the sidebar,
`←` and `→` set how wide the sidebar is. The **Windows** button closes the Settings page or the
Board if one is shown and sends the keyboard to the current window's terminal.

### Go to Window and Commands

One search box does two jobs. `open-window-picker` opens it to find a window; `open-command-palette`
opens it already in the commands mode. The **Go to window…** button at the bottom of the sidebar opens
it for windows too (it is left out while no window is open), and the first screen, which the
work area shows while no window is open, tells the key of Commands.

**Windows.** Type to narrow the list. Every word you type has to be found in the window's name, what
it asks or does, the title of a plan it owns, its room, its folder, its CLI or its status as
the sidebar words it; case and character width are ignored. What was found is marked, and what a row
has no place for, such as the folder, is added to it. Listed windows with the same name in the same
room or folder also show their folder, and those that share it too their window ID.

A window has one row: its status, its name, what it asks or does (else its newest plan, else its
status in words), its room (else its folder) and how long it has had its status. The current window
says **Current**.

- With nothing typed, the windows that need you come first under **Needs you**, then the rest under
  **Other windows**, both in the order of the sidebar. The first window that is not the current one
  is selected.
- With text typed, the list is one run. A window whose whole name is what you typed comes first,
  whether it needs you or not; case, character width and extra spaces are ignored. Then come the
  windows that need you, and then the rest. In both, the windows are grouped by their weakest word: names
  that start with it, names with a word that starts with it, names that contain it, and last the
  windows where a word is found only outside the name, fewer such words first. Windows that
  are alike in this are in the order of the sidebar.
- With nothing typed and no window open, the list offers **New window** instead.

**Commands.** A leading `>` turns the list into the operations, so the same box serves both modes:
type `>` in the windows mode to switch, delete it to switch back. The list holds every operation
except Commands itself, under the headings of the Keyboard section of Settings, with the key of
each at its right end. Typing narrows it by name, by words the name does not show (`stop` finds Interrupt window) and
by heading. The matches are grouped by name as the windows are (whole name, start, word start, inside,
another field). Within a group, the operations with fewer words found only outside the name come
first, then those that can run before those that cannot.

- An operation that would do nothing right now stays in the list, dimmed, with the reason beside it:
  **No window on screen**, **Close Settings to arrange windows**, **Only in Arrange freely**,
  **No windows open**, **No window to go to**, **Nothing needs you**, or why a window cannot be
  interrupted. `Enter` does nothing on it. The key of such an operation does nothing either, and
  **Tile windows** in the sidebar's view menu, and **Tile**, **Minimize all** and **Show all** in a
  room's menu, show the same reason.
- **Go to window…** in the list switches the box to the windows mode and keeps it open.

**Choosing.** `↑` and `↓` move, `PageUp` and `PageDown` move by a page, `Enter` or a click chooses,
and `Esc` closes. The box closes first, and the window or the operation you chose starts after that,
from where the focus was before you opened the box. A request for your permission cannot be answered
until the box has closed and the chosen row has started.

**While it is open.** The key that opens the other mode switches to that mode; the key of the mode
you are in does nothing. The other shortcuts do nothing, as they do in any dialog. The list follows
the windows as they change without moving the rows under you: a window that is gone loses its row,
and a new window is added at the end of its list.

### Escape Closes Chat, the Board or Settings

Pressing a plain `Esc` closes the Chat drawer, the Board page or the Settings page, whichever the
key was pressed in. This is fixed and not part of the keymap. It does not apply while that place
has already used the key (for example, an open mention list in Chat), and an `Esc` typed inside a
window still goes to the program running there.

- In Chat, the first `Esc` closes an open mention list and the next one closes the drawer. The list
  stays closed until you edit the text or move the caret out of that mention.
- If focus has left all of them without landing anywhere (for example, after you press an empty
  part of one), `Esc` closes the one you were last in.
- When one of them closes while it held focus, focus goes back to where you opened it from: another
  of them that is still open (the Chat drawer can stay open beside a page), or the window or sidebar
  row. One opened from its button in the sidebar returns focus to the open one you used most
  recently; with no other one open, focus goes to the current window if it is still the one you
  opened from, else to the first screen when no window is open, else to the start of the sidebar.
- Opening the Board while the Settings page is shown, or Settings while the Board is shown, replaces
  the page. Closing the new one then returns focus to where you were before you opened the first,
  not into the page that went away.

### While the Map Is Shown

The map shows every window at once, in place of the windows in the work area: a section for each
folder, with a tile for each of its windows in the order they were opened. The sidebar is a strip
meanwhile, however wide the application is, and gets its form back afterwards. `toggle-map`,
**See all** in a window's header and **See all windows** in a window's menu open it, with focus on
the tile of that window.

| Key | What it does |
|---|---|
| `←` `→` `↑` `↓` | Moves to the tile on that side, on to the next section at the end of one |
| `Home` `End` | Moves to the first or the last tile |
| `Enter` or `Space` | Opens the window of the tile; the keyboard goes to its terminal |
| `Tab` | Moves between the button back, the **＋** of each section and the tiles, which are one stop |
| `Esc` | Goes back to the window you came from, also from the strip |

- `toggle-map`, the button at the top right and **Windows** in the strip go back as `Esc` does. An
  `Esc` typed inside a window goes to the program running there and never opens or closes the map.
- Going back while you type in Chat leaves the keyboard there.
- When a window ends by itself while the keyboard is on its tile or in its menu, the keyboard goes to
  another tile.
- With the notifications or the list of the strip open over the map, `Esc` closes that first.
- **＋** beside the name of a section opens New window with the folder of that section filled in.
- With no window open `toggle-map` does nothing, and says **No windows open**.
- For the rest the map is a page like Settings, described next: the operations on the current window
  do nothing and say **No window on screen**, those that arrange the windows say **Leave See all to
  arrange windows**, choosing a window in any way listed there closes it, and a window that an AI
  opens, or that ends, does not. yagura asks for your permission on the card.

### While the Settings Page Is Shown

Settings is a page that takes the place of the windows in the work area. The sidebar, the
notification bar and the Chat drawer stay; the windows keep running but are not shown, so there is
no current window on screen.

- The operations on the current window do nothing, and say **No window on screen**. Those that
  arrange the windows (minimize, maximize, **Tile windows**, and a room's **Tile**, **Minimize all**
  and **Show all**) say **Close Settings to arrange windows**.
- Choosing a window closes the page and goes to that window: a row in the sidebar, a window in Go
  to window, next or previous window, next window needing you, the body of a notification bar
  card, a desktop notification, switching between Focus and Arrange freely, opening a new window, and the
  **Windows** button in the sidebar. Next and previous start from the window you were looking at
  before you opened the page.
- `Esc` in the page, its **✕**, the **Settings** button in the sidebar and `toggle-settings` close it.
- Closing a notification bar card (as described under the notification bar below) and
  `toggle-sidebar-focus` leave the page open and bring focus back into it, to the place in the page you were last in, else to the selected section in its nav.
- A window that an AI opens, or that ends, does not close the page.

### While the Board Page Is Shown

The Board is a page like Settings, and the rules above hold for it with these differences.

- The operations on the current window do nothing, and say **No window on screen**. Those that
  arrange the windows say **Close Board to arrange windows**.
- Choosing a window closes the page and goes to that window in every way listed for Settings,
  and so does pressing the card of a task under **Now**.
- `Esc` in the page, its **✕**, the **Board** button in the sidebar and `toggle-plans` close it. While a
  task's details are open, `Esc` in the page closes them first, and over a report or an instruction it goes back to the
  details. Closing a notification bar card and `toggle-sidebar-focus` leave the page open and bring focus back
  into it, to the place in the page you were last in.
- `Enter` on **Approve plan** acts once the plan has been on the page for half a second, and so does choosing a window in
  the menu of **Change owner…**.
- `Tab` goes through the plan's name, which opens the list of plans, the button to another plan that waits for your
  review, the `⋯` menu, **Approve plan**, and the cards of **Now**, **Next** and **Done** from top to bottom. Beside the
  card of a task with an open window, the next `Tab` is the button for its details. On the divider beside the details,
  `←` and `→` change their width.
- A window that an AI opens, or that ends, does not close the page. The page keeps what you
  changed in a plan's assignments until you apply or discard it (see
  [Plans](plans.md#the-board-page)).

### While Chat Is Open

`Tab` goes through everything in Chat, from the divider on its left edge to the button beside **Send**.

- On the divider, `←` and `→` set how wide Chat is.
- **Participants** opens and closes with `Enter` or `Space`. The arrow keys scroll the open list.
- The messages are a single `Tab` stop: the newest one, or the one you read when you have scrolled back.
  `↑`, `↓`, `Home` and `End` move from message to message. The time of the one with the focus is shown.
- From a message, `Tab` goes on to the code in it, which `←` and `→` scroll, and to **Show all** when the
  message is long.
- In the input, `Enter` sends and `Shift+Enter` starts a new line.

### Unsaved Changes in Settings

An edit you have not saved in Settings -- the role table under **Roles** (the prompts you have typed
under its rows included), and a profile's arguments
or **Model aliases** in its details under **Profiles** -- is kept as a draft until you choose
**Save** or **Discard**. Closing the page in any of the ways above keeps it, and opening the page
again shows it as you left it. While a draft is kept, the **Settings** button in the sidebar shows a
dot, and the section's item in the nav and the profile's row show **Unsaved**. The role table says
so above its rows, next to the one **Save** and **Discard** of the roles; in a profile's details,
the command and the **Model aliases** each keep their own **Save** and **Discard**. A change that arrives from elsewhere, such as an AI
saving the role table, does not replace your draft. A draft ends when it is saved or discarded,
when it reads the same as the saved value again, or when its profile is removed. Drafts live only
while the app runs: quitting yagura loses them without asking.

### Where Focus Goes Inside Settings, Chat and the Board

- A button, switch or menu item that cannot act right now stays in place, dimmed, and still takes
  focus: `Tab`, and the arrow keys in a menu, stop on it, and a screen reader reads why it cannot
  act (for example **Saving…**, **No changes to save** or **Already the shipped command**). Pressing
  it, with the pointer, `Enter` or `Space`, does nothing, and a menu stays open. A field that cannot
  be changed while it is being saved stays focusable and read only.
- **Add role** and **Add argument** put focus in the new row's field.
- **Edit** in the row of a role opens its fields under it, and **Hide fields** closes them; focus stays on that button.
  A role you have just added, and one with changes you have not saved, is open from the start.
- A role's **Prompt** is the last of its fields, folded. `Enter` or `Space` on its heading opens and closes
  it, as for any disclosure, and focus stays on the heading; `Tab` goes on into the text field. The
  text is read from the daemon when the heading is first opened (it reads **Reading the prompt…**
  meanwhile); a prompt you have typed is a draft like the rest of the role table. If the daemon
  cannot be asked, the Prompt folds again and Settings gives its usual refusal. **Save** is dimmed,
  and says why, while a prompt is longer than 16,384 bytes.
- When the row you are in goes away, whether you removed it or an AI or another client changed
  what it shows, focus moves to the next row, else to the row before it, else to the heading of the
  section. In a row, focus goes to its main control, such as the **Edit** button of a role or a task's
  card.
- When a button goes away because you pressed it, such as **Reset** or **Remove** beside a key, focus moves to the main
  control of its row, which is the key itself.
- When rows change order because of a change made elsewhere (a card moves to another column, the
  role table is read again), focus stays on the same control of the same thing.
- Opening Settings from the sidebar or `toggle-settings` puts focus on the selected section in its
  nav (**Permissions** the first time; after that, the section last shown while the app runs).
  Choosing a section in the nav leaves focus on it. Opening Chat puts focus in its input.
- **Notification settings** in the Notifications list opens Settings at the heading of the
  **Notifications** section. **How to install** on a notice opens the **Profiles** section at its
  heading, and then the row of that profile with its details open.
- Opening the Board from the sidebar, `toggle-plans` or **Open plan in the Board** in an owner window's menu puts
  focus on the page's heading, which is the name of the plan it shows. When you delete a plan, focus goes there too.
- Choosing a plan in the list of plans leaves focus on the plan's name. After **Approve plan**, focus is on
  **Approved** below the name.
- Opening a task's details puts focus on their heading, and closing them puts it back on the card or the button that
  opened them, unless it is on another part of the page, where it stays. Going back from a report or an instruction puts it on the button that opened that.
- When the place focus is going to is drawn only after yagura has read it (the profile row, the
  card you go back to), focus lands on the heading first and moves on once the place is
  drawn. If you have moved focus in the meantime, it stays where you put it. Nothing happens if you
  press a key while focus is on a heading.
- Focus never moves out of these into a window's terminal or the sidebar on its own, so what you
  type does not reach a CLI.

### Where Typing Goes After You Pick a Window or Close a Dialog

- When you pick a window yourself, what you type next goes to that window: its row in the sidebar
  (click, `Enter` or `Space`), a press on its frame (the title, the status or a resize edge in
  Arrange freely), or **Maximize** in its menu. After you switch between Focus and Arrange freely, focus goes to the
  terminal of the window the new view shows. Pressing `⋯` in the header leaves focus to the menu it
  opens.
- When you minimize or close a window, or reopen windows from the **Reopen windows** dialog, focus
  moves to the current window (or the start of the sidebar when none is left) only if it has
  nowhere to type into: it was on the window that went away, on a window's own buttons, or on nothing. A button in
  the sidebar that is still there keeps focus.
- The band and the card on which yagura asks for your permission never take the focus, and a click on
  their buttons leaves it where it is. When a request ends without your answer while focus is on it,
  **This request is over** takes its place and the focus; `Enter`, `Space` or `Esc` closes it, and a
  key you hold down does not. When its window goes away the focus stays on it. While you are in
  another application, a request that waits behind it takes its place, with the focus on **Deny**.
  When you have answered a request or closed **This request is over**, focus goes back to where it was
  before, else to the current window's terminal or the page shown.
  Opening a dialog or going to another application in between does not change where that is. When
  that request moves or has to wait because the windows changed, focus goes to **Deny** of the one in
  view.
  The next request does not take it either.
- When a dialog closes, whether you confirmed or cancelled it, focus goes back to where you opened it
  from, also to the `⋯` of a window. When that is gone, for a dialog about the current window (interrupt, close or
  rename), focus goes to that window while it is still the current one. Failing that, focus goes to
  the panel you were in, then in Focus to the card of a window that ended if one is shown, then to
  the current window if it is still the one you were on, else to the start of the sidebar.
- When you choose an item in a menu, the menu closes and focus goes back to the button that opened
  it before the item acts, or to the sidebar row when you opened its menu with a right-click,
  `Shift+F10` or the context menu key. An item that opens a dialog then follows the previous point once the dialog
  closes. A menu or the **Notifications** list that you close without choosing goes back to where you
  opened it from in the same way; when you press outside it, focus stays on what you pressed, if that takes it. The menu you open by right-clicking in a window's terminal gives focus back to the
  terminal.
- While no window is open, the work area shows the first screen, with the CLI and the folder to open one with. It takes
  no focus when it comes up. When focus has nowhere else to go, such as after you closed the last window, it goes to the
  screen as a whole, where `Enter` and `Space` open nothing; `Tab` moves on to its first control. **More options…** opens
  New window on what you chose there, and gets the focus back when that closes. When the daemon refuses what you sent,
  focus moves to the field the reason is about, or to **More options…** when that field is in New window. When you have
  moved elsewhere before the daemon answers, focus stays there, also when the window opens.
- When the daemon refuses what you sent from New window or Rename, or **Custom command** is left
  empty, the dialog stays open, focus moves to the field the reason is about, and the reason is
  read out. **More options** opens by itself when that field is in it. A reason that belongs to no
  field leaves focus where it was. While the dialog is sending, its fields stay usable and only
  **Open** or **Rename** shows that it cannot be pressed.
- New window asks for a CLI and a folder. The command stands under the CLI when **Custom command** is
  chosen; the role, the model and effort, the name and how the state is told are under **More
  options**, which is folded and says beside it what in it is not at its default. In the CLI list the arrow keys
  choose, and the folders in use are buttons that fill the **Folder** field.
- When `roles.toml` cannot be read, New window shows a notice and no **Role** choice, and Settings >
  Roles shows only that notice until a read succeeds. When it has rows, **More options** starts with a
  **Role** choice, on **None**. Choosing a role fills the CLI,
  model and effort from its row, and the window gets the role's prompt; changing those fields
  afterwards keeps the role, with the fields you chose. While a role is chosen, **Custom command**
  and a CLI that cannot take a role are disabled and say why beside them, and a role
  whose own profile cannot take one cannot be chosen. When the daemon refuses the role (there is no
  such row any more), the dialog stays open and focus moves to the **Role** choice.
- New window and the first screen start on the CLI of the last window you opened from either if that CLI can
  be used, else on the first one in the list that can be used, else on **Custom command**. Right after
  it opens, yagura reads the launch profiles, which the list is made of, again; if you have not changed anything in the dialog or
  pressed **Open** yet, even when it was refused, it picks again by the same rule from the list it
  read, and focus follows the new choice when it was on the previous one. Focus that was in a field
  the new choice no longer shows, such as **Custom command**, or that had fallen to the page, goes
  to the new choice too; focus on a field that is still shown stays there.
- A window an AI or another client opens joins Arrange freely behind your windows and does not become
  the current window, so keys you type, and shortcuts such as closing the current window, keep going
  to the window you were on. A window whose program exits by itself does not take focus either. A
  window that ends on its own, or that an agent closes, does not move you to another window: in
  Focus a card says which window ended and with what exit code, and offers **Go to** the next window
  or a new window. If focus was on that window, including on the menu of its frame or the **⋯** of
  its sidebar row, it goes to the card in Focus and to the start of the sidebar in Arrange freely, never
  into another window's program, so what you type does not reach another CLI; if it was anywhere
  else, it does not move. Only a window you close yourself moves you to the next one.
- Pressing a card on the notification bar, at the foot of the work area, is your own choice of what it
  offers. The whole card is one button: the notice's action runs, or the Notifications list opens on
  it. A card that arrives, is replaced or times out does not move focus, and a card's time stands
  still while the keyboard is in it. The bar is there only while it holds a notice, and it does not
  tell which windows wait for you.
- When a card that holds the keyboard leaves the bar, focus moves off it. After you close it with
  the pointer, focus goes back to the work area: the current window's terminal, or, while the
  Settings page is shown, the place in the page you were last in. After you close it from the
  keyboard, or when it leaves for any other reason (its time is over, or it no longer
  fits), focus goes to the **✕** of the next card, else of the card before it, and back to the work
  area in the same way when no card is left. Focus never lands on a card's body, where the next key
  would act.
- What the cards do can also be reached without them: `focus-next-attention` goes to the next
  window needing you, and `toggle-notifications` opens the Notifications list, whose rows carry
  each notice's action and, when it can be closed, its **✕**.
- When you choose a row in the Go to window and Commands box, the box closes first. A window you
  chose gets what you type next; an operation you chose runs from where the focus was before the
  box opened.

### How Keys Reach the Program

Programs running in a window can ask the terminal for a richer key format than the traditional one,
which cannot tell `Ctrl+Tab` from `Tab` or `Ctrl+Shift+a` from `Ctrl+a`.

- **Windows:** keys are sent the way Windows Terminal sends them. If the program asked for the Kitty
  keyboard protocol, every key is sent in the Kitty format; otherwise every key is sent in Win32
  Input Mode, which ConPTY, the PTY host, requests when a window starts. Only a symbol key outside
  yagura's fixed key table is sent in the traditional format.
- **macOS and Linux:** when a program asks for the Kitty keyboard protocol, yagura supports two of
  its flags, disambiguate and report-all-keys, and sends every key in the Kitty format. Otherwise
  keys are sent in the traditional format.
- **Ctrl+V on Windows:** when the clipboard holds text, yagura pastes it. When it holds something
  else (an image, for example), yagura passes `Ctrl+V` to the program, which reads the clipboard
  itself.
- **WSL windows** (a window whose program is `wsl`): `wsl.exe` turns Win32 Input Mode back into
  the traditional format and drops more of a key press than yagura's traditional format does (for
  example, `Shift+Enter` arrives as `Enter`). Every key is sent in the Kitty format if the program
  asked for it, and in the traditional format otherwise. A window whose command is a shell in which
  you run `wsl` yourself is treated as a Windows window.

## Changing a Key from Settings

Open Settings and choose the **Keyboard** section. Each operation has a row with its key, which is a
button; an operation without a key has **Set a key…** there. **Remove** (no key) is in the row of an
operation that has a key, and **Reset** (back to the default) in the row of one whose key is not the
default, which is marked **Changed**.

- Press the key, and yagura waits for the next key combination. Press that to assign it; `Esc` cancels.
  Until then the row has no **Remove** or **Reset**.
- A combination that another operation already uses is moved to the operation you are editing, and
  the other operation is left without a key. Both rows tell you when this happens.
- A combination yagura refuses (see [Keys yagura Refuses](#keys-yagura-refuses)) is not saved, and
  the row says why.
- A change is saved to `keymap.toml` first and takes effect only once the save has succeeded. If
  saving fails, the section says so and the key stays as it was.
- Changes apply at once; no restart is needed.

If `keymap.toml` could not be read when yagura started (it cannot be read as text, is not valid
TOML, or is too large), the section turns editing off rather than overwrite the file, and names
the file's path. Fix or delete the file and restart yagura.

## File Location

Windows:

```
%LOCALAPPDATA%\io.github.satoh-y-0323.yagura\keymap.toml
```

macOS:

```
~/Library/Application Support/yagura/keymap.toml
```

Linux:

```
~/.config/yagura/keymap.toml
```

(`$XDG_CONFIG_HOME/yagura/keymap.toml` when `XDG_CONFIG_HOME` is set.)

This is the same directory yagura uses for the rest of its user-owned configuration
(`playbook.toml`). The path is a single fixed join: yagura never searches parent directories for a
keymap.

The file is optional. Most installs never create it and run on the built-in defaults. The Keyboard
section of Settings creates it the first time you change a key.

## File Format

The file is TOML with a single `[keys]` table. Each key is an *action id* (see the table above)
and each value is the key combination for that operation. An empty string means the operation has
no key:

```toml
[keys]
focus-next-window = "Ctrl+Shift+PageDown"
open-window-form = "Ctrl+Shift+n"
toggle-chat = ""
```

Only the operations you want to change need a line. The file is merged **on top of** the defaults:
an operation without a line keeps its default key (none, for the operations marked "—"), unless a
line took that key for another operation, in which case it has no key. The Keyboard section writes only the operations that differ
from the defaults.

Anything outside `[keys]` is ignored. A file whose `[keys]` table is missing or empty simply
changes nothing.

### Writing a Key

A key is written as modifiers followed by a key name, joined with `+`:

```
Modifier+[Modifier...]+Key
```

- **Modifiers** are `Ctrl`, `Alt`, `Shift` and `Meta`, and must appear **in that order**
  (`Ctrl+Shift+n` is valid; `Shift+Ctrl+n` is not). A modifier may not be repeated. `Meta` is
  `Cmd` on macOS and the Windows key on Windows.
- **Letters** are lowercase: `n`, `w`. A single uppercase letter such as `Ctrl+Shift+N` is not
  accepted; add `Shift` as a modifier instead.
- **Other keys** use their DOM names, which start with an uppercase letter: `ArrowRight`, `Enter`,
  `Tab`, `Escape`, `Home`, `PageDown`, `F5`.
- **A symbol** is the character that key types: `,`, `.`, `;`. Because `+` separates the parts of
  the combination, the `+` key is written `Plus`, and the space bar is written `Space`. A symbol
  typed with Shift is written as the character that comes out plus the `Shift` modifier, for
  example `Ctrl+Shift+?`.
- The key is matched exactly: `Ctrl+Shift+n` fires only when Ctrl and Shift are held and Alt and
  Meta are not.

## Keys yagura Refuses

Keys are shared with the programs running in your windows, so yagura refuses combinations that
would take a key away from them or that the system already owns. The same rules apply to the
Keyboard section, the default table and the file.

| Rule                                      | Refused because                                                                 |
| ----------------------------------------- | ------------------------------------------------------------------------------- |
| Not a key combination                     | The text cannot be read as modifiers plus a key (wrong order, unknown modifier, uppercase letter, empty key). |
| No modifier, or `Shift` alone             | A key without `Ctrl` or `Cmd` would be taken from the programs in your windows.  |
| `Alt` (Option) without `Ctrl` or `Cmd`    | Programs in your windows use `Alt` combinations for their own commands.          |
| `Ctrl+Alt` with a character key           | Some keyboard layouts type characters with `Ctrl+Alt` (it is how `AltGr` is reported). |
| `Ctrl+Shift+c` and `Ctrl+Shift+v` (Windows and Linux) | Kept for copy and paste.                                    |
| The app menu's keys (macOS)               | `Cmd+Q`, `Cmd+W`, `Cmd+H`, `Cmd+M`, `Cmd+Z`, `Cmd+X`, `Cmd+C`, `Cmd+V`, `Cmd+A`, `Shift+Cmd+Z`, `Option+Cmd+H` and `Ctrl+Cmd+F` belong to the native menu. |
| A key that reaches the shell or CLI       | With `Ctrl` the window would receive something the same key does not send without `Ctrl` (for example `Ctrl+r` searches shell history, `Ctrl+a` moves the cursor to the line start, and `Ctrl+Shift+ArrowRight` moves it by a word). Try adding `Shift`, or use another key. |
| A key that reloads the GUI                | `Ctrl+Shift+r` on Windows and Linux, and `Cmd+R` and `Shift+Cmd+R` on macOS, are kept switched off (see [Keys That Reload the GUI](#keys-that-reload-the-gui)), so a shortcut on them would never run. The other reload keys are already refused by the rules above. |

### Entries That Are Discarded

When yagura reads the file, an entry is discarded, and the rest of the file stays in effect, when:

- its name is not one of the action ids in the table at the top of this page,
- its key is refused by a rule above,
- an earlier operation (in the order of the table at the top of this page) already took the same
  key.

A discarded entry leaves that operation on its default key. yagura shows a notice at startup with
the number of discarded entries.

Saving from the Keyboard section writes only the entries yagura kept, so the discarded ones (unknown
operation names and refused keys) are removed from the file.

## When the Whole File Is Ignored

Some conditions reject the file as a whole. In every case yagura falls back to the built-in
defaults and keeps running.

| Condition                                                                    | Reported as    | Notice shown |
| ---------------------------------------------------------------------------- | -------------- | ------------ |
| No `keymap.toml` at that path (or the configuration root cannot be resolved) | `not_found`    | No           |
| The path exists but cannot be read as text (a directory, invalid UTF-8)      | `read_failed`  | Yes          |
| The text is not valid TOML, or `[keys]` is not a table of strings            | `invalid_toml` | Yes          |
| The file exceeds the size limits below                                       | `too_large`    | Yes          |

A missing file is the normal way to run on the defaults, so it is the one outcome that stays
silent.

### Size Limits

| Limit                                          | Value                | Checked        |
| ---------------------------------------------- | -------------------- | -------------- |
| File size                                      | 65536 bytes (64 KiB) | While reading  |
| Entries in `[keys]`                            | 200                  | After parsing  |

Exceeding either limit discards the entire file. A saved keymap that would exceed a limit is not
written.

## Applying Changes

- The Keyboard section applies a change immediately, once it has been saved.
- Editing `keymap.toml` by hand takes effect the next time yagura starts; there is no reload
  command and no file watcher.

## Keys That Reload the GUI

The keys a web view uses to reload its page do nothing in yagura: `F5`, `Shift+F5`, `Ctrl+F5`,
`Ctrl+R` and `Ctrl+Shift+R` (on macOS, `Cmd+R` and `Shift+Cmd+R`), so a stray press cannot reload
the window and interrupt your session. `Ctrl+R` typed inside a window still reaches the program
running there (a shell's history search, for example); on macOS `Ctrl+R` is not treated as a
reload key at all.

None of these keys can be given to an operation.

## Browser Keys on Windows

On Windows, the keys that open the web view's own browser features do nothing in yagura: print
(`Ctrl+P`), find (`Ctrl+F`), zoom, history navigation and the like. This covers every
key the web view handles as a browser, including combinations yagura has no default for, so a key
you remove from an operation (for example `Ctrl+Shift+T`) does not open a browser feature either.
Keys that edit or move through text (`Ctrl+A`, `Ctrl+C`, `Ctrl+V`, `Ctrl+Z`, the arrow keys) keep
working, and so do yagura's own shortcuts.

## Troubleshooting

- **A key I typed in a window does not reach the program.** Another operation owns that
  combination. Open Settings > Keyboard, find the operation and change or remove its key.
- **The Keyboard section says changes are turned off.** `keymap.toml` could not be read. Fix the file
  (valid TOML, `[keys]` values are quoted strings, within the size limits) or delete it, then
  restart yagura.
- **A startup notice says entries were discarded.** Re-check the spelling (modifier order
  `Ctrl` → `Alt` → `Shift` → `Meta`, lowercase letters, DOM names for special keys), the action
  ids, and the rules in [Keys yagura Refuses](#keys-yagura-refuses).
- **A startup notice says the keymap could not be loaded.** The whole file was rejected; see
  [When the Whole File Is Ignored](#when-the-whole-file-is-ignored).
