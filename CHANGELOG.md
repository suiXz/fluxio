# Changelog

All notable changes to Fluxio are listed here. Versions follow [Semantic Versioning](https://semver.org):
a minor version brings new features, and a patch version only fixes.

## [1.5.1] - 2027-01-01

### Fixed

- SVG images are drawn by a newer version of resvg: some that made it crash or never end now show, and filters are
  drawn faster.

### Security

- On Linux, updated the libraries that talk to the desktop (RUSTSEC-2026-0751 and RUSTSEC-2026-0752).

## [1.5.0] - 2026-12-31

### Added

- The plan of an interactive rebase is tried out each time you change it, without touching your files or your branches.
  It says which commit would stop on a conflict, and in which files. The commits that will be left are listed beside it.
  This needs git 2.40 or later.
- Dropping a branch on another one says at which commit a rebase would stop.
- In a conflict of several lines, click on the number of a line to take it, from one side or both.
- *Original*, in the conflict editor, shows the file as it was before the changes of both sides.
- Find in a file: ⌘F (Ctrl+F) looks in the diff or the blame that you are reading.
- Shortcuts for the everyday actions: fetch, pull, push, new branch, stash, stage all and the commit message. ⌘/
  (Ctrl+/) lists every shortcut, by name or by key.

### Changed

- A fetch takes away the remote branches deleted on the server. A setting keeps them.

## [1.4.1] - 2026-12-31

### Changed

- Scrolling redraws less: the scrollbar only shows when you scroll, and fades sooner.
- Fluxio is built with the latest versions of two of its libraries.

## [1.4.0] - 2026-12-31

### Changed

- A huge history shows its most recent commits at once, and the rest follows by itself: with 350,000 commits, half a
  second instead of five. What has to count the commits, such as deleting a branch, pushing or rebasing, waits for the
  rest and says so.
- It also takes far less memory: under 200 MB instead of 1.3 GB for the same repository.
- When git keeps an index of the commits (`git commit-graph write --reachable`), Fluxio reads it. It never writes one.
- Commits of the same second are now sorted by their hash.

### Security

- On Linux, updated the libraries that talk to the desktop (RUSTSEC-2026-0740 and RUSTSEC-2026-0741).

## [1.3.0] - 2026-12-29

### Changed

- Large repositories, with tens of thousands of commits, no longer freeze the window:
  - when many branches are chosen in the left panel, as after *Select Merged*;
  - when a branch is hidden, shown again, or dragged onto another one;
  - when the menu of a commit opens, or at the first letter typed in the command palette.
- A refresh only reads the new commits, instead of the whole history.
- The diff of a very long file with many changes shows much sooner.

## [1.2.0] - 2026-12-28

### Added

- Check out any commit: double-click it, or right-click it, then choose a branch that is on it, a new branch, or no
  branch just to look. On no branch, the graph marks the commit, and the toolbar leads back to the branch you left,
  after listing the commits that no branch keeps.
- Fluxio can fetch by itself, every 5, 10, 30 or 60 minutes, for the repository on screen. It is off until you
  choose it, in *Settings › Git* or at the first launch, and the menu of Pull turns it off for one repository.
- A *Git journal* tab beside the terminals: the commands that Fluxio runs, what git answered, and how long they
  took. Passwords and tokens are hidden, and nothing is written on the disk.
- The windows over the graph move by their title, to show the commits behind.
- The default profile has a shortcut to the settings of git, where commits are signed.

### Changed

- In the left panel, sections and folders are easier to tell apart, with one color for each section.
- A refused checkout of a commit names the files in its way.
- The bubble of a label in the graph lists every branch and tag on the commit.

### Security

- On Linux, another program of the same session could cut Fluxio off from the desktop (RUSTSEC-2026-0724).

## [1.1.0] - 2026-12-27

### Added

**Conflicts**

- A list of the files in conflict: take one side for one or several files, and put a resolved file back in
  conflict.
- *Take All* takes one side for all the conflicts left in a file.
- A wand resolves the conflicts where both sides changed different words, and shows what it took from each.

**First launch**

- One more step, *Fluxio on your computer*: how Fluxio gets its updates, the editor and the terminal it opens,
  the `fluxio` command, and the applications menu on Linux.

### Changed

- Fluxio downloads a new version by itself, then asks whether to restart. This is the choice at first, and it
  replaces *Notify Me* once in the settings of 1.0; *On Demand* stays as it was.
- At the first launch, Fluxio does not look for a new version before you are done with the steps.
- In the conflict editor, the buttons stand between the columns, bands link each block, and what was merged by
  itself can be taken out.

### Fixed

- *Check* in the settings and *Check for Updates…* in the About window start a search, and the settings say what
  it found.

## [1.0.1] - 2026-12-27

### Changed

- Fluxio is built with the latest versions of three of its libraries. One of them, serde, had its version in
  use withdrawn by its authors.

## [1.0.0] - 2026-12-27

### Added

**Updates and git**

- Fluxio updates itself. Once a day it looks for a new version and tells you; nothing is installed without
  your click, unless you choose *Automatic* in *Settings › General*. *On Demand* never connects by itself.
- The Mac app comes with its own git and Git LFS, used when none is installed or when you choose them in
  *Settings*.
- *Track with Git LFS…* on a file, and *Git LFS…* in the Repository menu, choose what Git LFS keeps. Large
  files show their sizes instead of a diff.
- Sign your commits and your tags with an SSH or a GPG key. The details of a commit say whether it is
  signed, by whom, and whether the signature is good.
- Create an SSH key in *Settings*, and see the ones you have.

**Commits and files**

- *Commit and Push* in one go, and messages that start from a template.
- Discard a hunk or some lines. *Undo* now brings back what was discarded, new files included.
- *Redo* after an undo, and a checkout can be undone.
- The changed files can show in their folders, and all the files of a commit can be browsed.
- Take only some files of a stash, and rename it.
- *Git Hooks…* shows, adds, changes, tries and turns off the hooks of a repository, and shares them with
  the team. Those that a repository brings never run until you turn them on. When a hook refuses, the
  message names it; a slow one can be stopped, and the hooks can be passed over once.

**Branches and graph**

- Drag a branch onto another one to merge, rebase or push. Fluxio says first whether to expect a conflict.
- Double click on a remote branch that you also have here: move yours forward, put it back, or create
  another one.
- Delete several branches at once, and delete a branch on its server. *Undo* brings them back.
- Push any branch where you want, and choose the one it follows.
- Join a branch as a single commit.
- Rest the pointer on a branch to bring out its commits, and pin one to the left of the graph.
- Lock a worktree, and delete its branch along with it.
- GitFlow: set it up, start a feature, a release or a hotfix, and finish it step by step.

**Diffs and patches**

- Wrap long lines, show the whole file, and see images before and after.
- Compare a commit, a branch or a stash with your uncommitted changes.
- Export commits or changes as a patch, and apply one.
- Open a diff or a conflict in another application.

**Repositories**

- Favorites stay above the recent repositories.
- Profiles: a name, an e-mail and keys for each group of repositories.
- Clone only the last commits, receive the old files on demand, or choose which folders are on the disk.

**Terminal and editor**

- A terminal under the graph (⌃\`, or Ctrl+\` on Linux and Windows), with several tabs.
- Edit a file of the working folder beside its diff. The editor can be turned off in *Settings*.

### Changed

- The check boxes and the small signs of the buttons are drawn for each theme.
- The author, date and SHA columns are resized from any row, not only from the headers.

### Fixed

- The shortcuts answer in a repository that has no commit yet.
- A clone stopped just as it ends leaves nothing behind.

## [0.27.0] - 2026-12-26

### Added

- Linux has a download: one file, an AppImage, for a PC with an Intel or AMD processor. *Settings ›
  General* adds Fluxio to the menu of the applications, and the `fluxio` command to the terminal.
- Windows has a download too: an installer that needs no administrator password, with the Start menu and
  the `fluxio` command. It is not signed yet, so Windows warns when it is opened.
- *Open in* and *Settings* find the editors and the terminals of Linux and Windows, and Fluxio has its
  icon there.
- When a server asks for a login, Fluxio asks you, for a clone, a fetch, a pull or a push: user name and
  token, passphrase of an SSH key, or password. Before, the action failed when git had no answer ready.
- The first connection to an SSH server shows its fingerprint, and says whether it is the one that the
  best known sites publish.
- What you type can be kept in the keychain of the Mac, in Windows or in the keyring of Linux. *Settings*
  lists what is kept, and forgets it.

### Changed

- When a server refuses, the message says why: login, rights, repository not found, SSH key, or no answer.

### Fixed

- Fluxio opens on a Linux that has none of the usual fonts.

## [0.26.0] - 2026-12-25

### Added

- Choose several uncommitted files with ⌘ click or ⇧ click, then stash, stage, unstage or discard them
  together. The stash of a few files can have a name, and the other files do not move.
- Take a file as it was in a commit, or just before it, with a right click on it in the commit, in its
  history or in a comparison. If the file has changes never committed, Fluxio asks first and can stash them.
- Ignore a new file, the files with its extension or its folder: one line is added to `.gitignore`, and
  *Undo* takes it back.
- For those who build Fluxio from its code, it now runs on Windows as well as on Linux, with Ctrl
  shortcuts, a title bar with the menus, and files followed as they are saved. There is no download for
  these systems yet.

### Fixed

- *Undo* no longer disappears when the files are read before the history.
- One wrong value in the settings file no longer erases the other settings, and Fluxio tells when the
  settings could not be saved.
- A shell profile that leaves a program running no longer makes Fluxio wait ten seconds and lose the
  search path of the terminal.
- In a repository that uses Git LFS, changed files show when Fluxio is opened from the Dock too, and
  submodules with LFS files no longer look changed when they are not.
- The keyboard follows what the middle of the window shows, such as a diff, a blame or a rebase plan.

## [0.25.0] - 2026-12-24

### Added

- A new look, in three themes, each in light and dark: *Lagon*, the default, see-through like a native
  Mac app; *Galet*, quiet and outlined; *Récif*, with bold blocks of color. Choose one in Settings, at
  the first launch or from the command palette; it applies at once.
- A new logo.
- The transparency of the window can be set, or turned off, in Settings.
- Settings sorted by category, in a side menu.
- Four short steps at the first launch: language, style, git, first repository. They also ask for the
  name and email put on commits when git does not have them, and can be shown again from Settings.
- Columns of the graph resize by dragging their edge; a double click gives the first width back. In a
  narrow graph, the last branches pile up at its edge.
- Select text with the mouse in the diff and the blame, and copy it with ⌘C or a right click.

### Changed

- Labels in the graph say which branch is the current one, and which are on this computer or on a remote.
- The lanes of the graph have more room.

### Fixed

- Searching by file finds a part of a name, not only the exact name.
- Searches by content and by file start on their own shortly after the last letter, without Enter.

## [0.24.0] - 2026-12-24

### Added

- Search the whole history from the band that ⌘F opens above the graph. *Message* reads titles,
  descriptions, authors and hashes; *Content* finds the commits that add or remove a text; *File*
  finds the commits that change a file or a folder.
- Filters that add up, with or without a text: author, dates, file or folder, current branch.
- Results arrive while the search runs, with its progress and a *Stop* button. The graph stays whole:
  the other commits are dimmed, and results in hidden branches are counted.
- The files that match come first in the details, and their diff opens at the first match, highlighted.

## [0.23.0] - 2026-12-24

### Added

- *Put … Back Here…* on any commit of the graph: the changes of the commits that leave stay staged,
  stay unstaged or leave the files, as with `git reset --soft`, `--mixed` or `--keep`.
- *Erase Everything* in the same window, as with `git reset --hard`: it lists the files it erases
  first. *Undo* brings them back, except your own files that git replaces for good, shown apart.
- *Erase the Uncommitted Changes…* on the current commit, with the same list and the same *Undo*.
- *Undo This Commit* on the last commit of the graph: its files stay staged and its message comes back.
  Fluxio asks first when the commit was already pushed, and offers a revert.
- *Undo* also takes back a commit, an amend, a dropped stash and a deleted branch.
- Deleting a branch lists the commits that only it keeps; *Delete Anyway* goes on.

## [0.22.0] - 2026-12-24

### Added

- Select several commits in the graph: ⌘ click adds or takes out one, ⇧ click goes on to a commit and
  follows the branch, ⇧↑ and ⇧↓ take one more or less, Escape ends. The panel on the right lists them.
- Cherry-pick or revert the selected commits in one go, one new commit each. A conflict on the way
  says how far the series is; *Undo* and *Abort* take the whole series back.
- *Squash into One…*, *Fixup into the Oldest…* and *Drop These Commits…* open the interactive rebase
  with the plan already set. Nothing runs before you start it.
- Copy the SHAs or the summaries of the selected commits, or compare two of them.
- The command palette offers what can be done with the selected commits.

### Changed

- A series that a changed file or a merge would stop halfway is refused before anything runs. It names
  the files, and offers to stash them.
- A revert that is part of a series can skip a commit, as a cherry-pick does.

### Fixed

- A series of cherry-picks or reverts started in a terminal and stopped between two commits now shows
  its banner. When going on would leave a commit out without a word, only *Abort* is offered.
- Keeping an empty commit during a series now goes on with the rest of the series.

## [0.21.0] - 2026-12-24

### Added

- Command palette (⌘P, *View › Command Palette…*): type a few letters to find an action, a branch, a
  tag or a file. Words come in any order, without case or accents, and an action is found by its
  English or its French name. What cannot be done now stays in the list, greyed, with the reason.
- Enter shows a branch or a tag in the graph, even a hidden one; ⌘Enter checks it out. Enter lists the
  history of a file from HEAD, or shows its diff if it was never committed; ⌘Enter opens it in your
  editor. Tab lists the other actions of a branch, a tag or a file.
- *Checkout a Branch…*, *Merge a Branch into…* and *Rebase … onto a Branch…* ask for the branch in the
  palette.
- With nothing typed, the palette offers the operation in progress, your last five choices in this
  repository and the actions of the toolbar. Its last line searches the commits for what is typed.
- *Fluxio › About Fluxio*: the version, the system and the chip, with a button to copy them, and
  links to the list of versions, the source code and the licenses of the packages.
- *Fluxio › Install the fluxio Command…* adds the `fluxio` command to the terminal, without a
  password, and the same entry removes it. A file that is not from Fluxio is never replaced.

### Changed

- The entries of the toolbar and of the side panel that have nothing to do are greyed, such as *Pop*
  without a stash or *Fetch* without a remote.

### Fixed

- Rebasing onto a branch without any commit in common did nothing: the entry is now greyed and says
  why.

## [0.20.0] - 2026-12-24

### Added

- Clone a repository (⇧⌘O, *File › Clone a Repository…* or the welcome screen): address, folder,
  name taken from the address, with or without submodules. The clone runs in its own tab with its
  stage, percentage and size while the other tabs stay usable, then becomes the repository. *Stop*
  leaves nothing behind; a failure is explained, with *Try Again* and *Edit…*.
- Start an empty repository (⌘N, *File › New Repository…* or the welcome screen): folder and first
  branch. The window tells what the folder already holds, and opens it if it is a repository.
  Opening a plain folder offers to make a repository of it.
- Every remote is in the side panel, even before its first fetch, with its address on hover. Right
  click to fetch from it alone or copy its address; add, rename, change or remove a remote. Before
  a removal, the window tells which branches disappear from here and which will follow nothing.
- Passwords and tokens written in an address are hidden on screen and in the messages of git, and
  left out of a copied address.
- A remote changed from a terminal shows at once.

## [0.19.0] - 2026-12-23

### Added

- Reflog in the side panel (⌘Y, *Repository › Reflog*, or *Reflog of …* on a branch): where HEAD or
  a branch has been, grouped by day, with each action (commit, amend, checkout, merge, pull, rebase,
  reset, cherry-pick…) and its `name@{n}`. A rebase or a run of cherry-picks folds into one line.
- Commits that no branch holds any more are marked *off the branches*; a checkbox keeps only them,
  and a search filters by message, SHA or name. Choosing an entry selects its commit in the graph,
  or shows a commit off the graph under the list, with a warning and its files.
- From an entry: create a branch or a tag there, checkout, cherry-pick, compare with the current
  branch, or copy its SHA or selector.
- *Put ‹branch› Back Here…* moves the current branch to an entry with `git reset --keep`, after a
  window that lists the commits leaving the branch and those coming back, and warns about commits
  never pushed. *Undo* moves it back.

## [0.18.0] - 2026-12-14

### Added

- Submodules section in the side panel: each submodule with its folder, its commits and a badge for
  what it needs (not initialized, other commit with how far ahead or behind, modified, in conflict,
  missing). A double click or *Open in a Tab* opens a submodule in its own tab, marked with a
  submodule icon; a double click on one never cloned offers to initialize it.
- Initialize or update a submodule, update them all, or synchronize their URLs from the menus.
- After a checkout, pull, merge or rebase, a message names the submodules left on another commit,
  with an *Update* button. With *Update submodules automatically* (Settings › Git, off by default)
  they are updated at once; a modified submodule is never moved and is named instead.
- A changed submodule shows its old and new commit and the commits between them, instead of
  `Subproject commit` lines. Discarding it puts it back on its commit; in a conflict, the side kept
  gives its commit.
- Add a submodule from a window: the repository to clone, its folder (named after the repository)
  and an optional branch. Remove one: the window counts the changed files and the commits no remote
  has that would be lost; its tab closes first. *Undo* brings it back until the removal is committed.

## [0.17.0] - 2026-12-13

### Added

- Worktrees section in the side panel: the main worktree and the linked ones, with their branch or
  detached commit, their folder, a lock icon and a note when the folder is gone. A double click or
  *Open in a Tab* opens a worktree in its own tab, marked with a worktree icon.
- A branch checked out in another worktree is marked in the side panel and on the graph; checking
  it out goes to that worktree instead of failing, and it cannot be renamed or deleted from here.
- New worktree from a branch, a remote branch, a commit or the Worktrees section (right click). The
  folder is proposed next to the repository, named after it and the branch; a taken branch name or a
  folder that is not empty is refused before git runs. A box opens the new worktree in a tab.
- Delete a linked worktree: the window counts the changed and untracked files that would be lost
  and says when the worktree is locked, then deletes it anyway. Its tab closes first. There is no
  *Undo*; the branch and its commits stay.
- Clean up a worktree whose folder is gone, or all of them from the Worktrees section.

## [0.16.0] - 2026-12-13

### Added

- Create a tag from a commit, a branch or the Tags section (right click): annotated with a message
  by default, or lightweight. The next version is proposed as its name, and a box pushes it at
  once, remembered for each repository.
- Commit details list the tags on the commit, with the tagger, the date, the message and whether
  the tag is signed (the signature is not checked).
- Tags are sorted as versions, newest first, in the side panel and on the graph labels; hovering a
  tag says whether it is annotated or lightweight, its commit, its tagger and its message.
- Tag menu, in the side panel or on its graph label: check out the tag (detached HEAD, after a
  confirmation), create a branch from it, push it to a remote, or copy its name. *Push All Tags* in
  the Tags section.
- Delete a tag here, or here and on a remote, with *Undo* for the local deletion.

## [0.15.0] - 2026-12-13

### Added

- Interactive rebase, without a text editor. *Interactive rebase of ‹branch› from here…* on a commit
  opens a plan of the commits after it in place of the graph. Drag a row or press ⌥↑ / ⌥↓ to move a
  commit, and choose its action from its menu or with a letter: pick, reword, edit, squash, fixup,
  drop. The summary counts the commits before and after.
- Squash and reword messages are written in the plan; a squash or fixup joins the commit below, and
  cannot apply to the oldest one.
- Commit menu shortcuts: *Reword…*, *Squash into the Commit Before*, *Fixup into the Commit Before*,
  *Drop This Commit…*; they open the plan already set.
- A rebase stopped to edit a commit says so on the banner; *Continue* adds the staged files to that
  commit. It works the same for a rebase started in a terminal.
- Rebase the current branch onto another one from the branch menu, directly or through the plan.
- The plan warns about commits already on the followed branch, and can move the other local
  branches that point at its commits.
- At the end, a message says how many commits came out, with *Undo* (the moved branches go back
  too) and, when pushed commits were rewritten, *Force push…*.
- When changed files keep a rebase from starting, the message offers to run it again with them
  stashed.

## [0.14.0] - 2026-12-12

### Added

- Cherry-pick a commit onto the current branch (right click on it). For a merge commit, Fluxio asks
  whose changes to copy.
- Revert a commit of the current branch (right click on it). For a merge commit, Fluxio names the
  branch whose changes it takes away.
- Merge a branch or a commit into the current branch (right click on it, in the graph or the side
  panel). The merge window shows how many commits come in, the way to join (fast-forward when
  possible, always a merge commit, or fast-forward only), kept for each repository, and the message
  of the merge commit.
- An entry that cannot apply stays greyed in the menu, with its reason next to it: already in the
  branch, no branch checked out, an operation in progress.
- Staged files stop a cherry-pick, a revert or a merge before it starts, with a button to stash them.
- A cherry-pick or a revert stopped by conflicts shows the banner and opens in the conflict editor,
  as a merge does, also when started in a terminal. A cherry-pick that became empty can be skipped
  or kept as an empty commit.
- *Undo* in the message after a cherry-pick, a revert or a merge, and *Undo Last Action* in the new
  *Repository* menu: the branch goes back where it was while it has not moved since, or a revert is
  made when the commit was already pushed.
- Check out a branch with a double click on its label in the graph.
- Conflict editor: ⌥↓ / ⌥↑ go to the next or previous conflict, ⌥⌘← / ⌥⌘→ / ⌥⌘B take a side or
  both, ⌘S saves; the three columns scroll together.
- When changed files keep a rebase pull from starting, *Stash and rebase* runs it with
  `--autostash`.

### Fixed

- The conflict editor asks before losing unsaved choices (Esc, another file, a diff), and a double
  click on *Save* no longer gets past the warning about a file changed on disk.
- After a rebase pull, the selection follows HEAD instead of staying on the old commit.

## [0.13.0] - 2026-12-09

### Added

- Resolve conflicts in Fluxio, on three columns: your work on the left, the result in the middle,
  what comes in on the right, each named by its branch and commit. Open it with a click on a file in
  conflict, or with *Resolve in Fluxio* in the banner.
- Everything git merges by itself is already in the result. Each conflict left shows in yellow:
  » or « takes one side, ⇅ takes both and swaps their order. The result is an editor: typing in a
  conflict counts as choosing it, and ⌘Z makes it to choose again.
- *Save and Mark Resolved* writes the file, stages it and opens the next file in conflict. It warns
  before replacing a file changed or resolved elsewhere, and waits while git is busy.
- A file deleted on one side, a binary file, a link or a large-file pointer: keep one version, or
  delete the file.
- A stash applied with conflicts opens in the editor too.

## [0.12.0] - 2026-12-09

### Added

- A toolbar above the graph: the current branch and the one it follows, then *Pull*, *Push*,
  *Branch*, *Stash* and *Pop*. Commits to pull and to push show as ↓ and ↑ on the buttons and next
  to each local branch.
- Pull by merge (when needed), fast-forward only, or rebase, chosen in the *Pull* menu for each
  repository. A fast-forward pull on a branch that has diverged changes nothing and offers a merge or
  a rebase.
- Push the current branch; the first push creates it on the remote and follows it. A branch started
  from another one is never pushed onto it without asking.
- Force push, from the *Push* menu or when a push is refused. It lists the commits the remote branch
  would lose and uses `--force-with-lease`: when the server has moved since the last fetch, nothing
  is sent.
- A merge or rebase stopped by conflicts shows a banner: open the files in your editor, mark each one
  resolved, then *Continue*, *Abort*, or *Skip this commit* during a rebase. It also shows for a
  merge or rebase started in a terminal.
- Messages stack at the bottom right of the graph and leave after ten seconds, or stay while the
  pointer is on them; errors stay until closed. They replace the error windows.

### Changed

- *Fetch* moved from the side panel to the *Pull* menu, and *Stash* to the toolbar.

## [0.11.0] - 2026-12-08

### Added

- Stage and unstage files, one by one or all at once, in two separate frames.
- Stage or unstage part of a file from its diff: a hunk, a line from its margin, or several selected
  lines (⇧ for all those in between).
- Commit with a title and a description (⌘↵). When a hook refuses, what it says is shown and the
  message stays. The message being written is kept for each repository.
- Amend the last commit, from the form or from its menu. Fluxio warns when it is already on a remote.
- Stash every uncommitted file under an optional name; *Pop*, *Apply* and *Drop* from the menu of a
  stash. A conflict keeps the stash and names the files.
- Discard the unstaged changes of a file, or all of them. It always asks first.

### Changed

- In lists of files, the status has a color and the folder is dimmed before the name.
- The right panel is a little wider.
- The menus say *Checkout* instead of *Switch to This Branch*.

### Fixed

- Settings open on the screen in use, not always on the main one
  ([#62](https://github.com/suiXz/fluxio/issues/62)).
- Messages that were only in English are translated into French, and so is the menu of the text
  fields.
- The text of the red buttons can be read.
- The window no longer jumps during a short action.

## [0.10.0] - 2026-12-08

Fluxio now acts on repositories, with your own `git`.

### Added

- Switch to a branch with a double click in the side panel, or from its menu; a remote branch gives a
  local one that follows it. When git refuses, nothing changes and the files in the way are listed.
- Create a branch on a commit, a branch or a tag; rename a local branch; delete a merged one (right
  click).
- *Fetch* button above the branches. Nothing is fetched unless you ask.
- First launch screen: language, theme, and which `git` to use. All of it is in Settings too. It is
  also shown once after an update.

## [0.9.0] - 2026-12-08

### Added

- Uncommitted changes: a dotted row above the commits, linked to the checked-out one. The side panel
  lists the files in two groups, unstaged and staged for the next commit; a click opens the diff,
  which follows the file while it is being edited.
- The row updates when a file is saved or staged. On Linux, saved files are read when the window
  comes back to the front.

### Changed

- The README describes where Fluxio is going: a complete Git GUI, step by step. This version still
  never writes to a repository.

## [0.8.0] - 2026-12-07

### Added

- Right click on a changed file to open it, as it is on disk, in an editor, or to open its folder in
  a terminal. Settings lists the known applications installed on the Mac, and *Other…* picks any
  other one.
- Tabs can be moved with the mouse; their order comes back at the next launch.
- The branches, tags and stashes hidden from the graph stay hidden the next time the repository is
  opened. New ones are shown.

### Fixed

- After `git stash`, a hidden stash stays hidden instead of the new one.

## [0.7.0] - 2026-12-07

### Added

- Launched from the Dock or the Finder, Fluxio brings back the tabs of the last session. Only the
  one on screen is read at launch; the others are read when they are first shown.

### Changed

- The zoom scales the whole layout, not only the text: rows, columns, graph, panels, tabs, diff and
  blame. Lists stay on the same rows ([#5](https://github.com/suiXz/fluxio/issues/5)).
- The commit message keeps a minimum width; when space runs out, the Author, Date and SHA columns
  are cut first.

### Fixed

- Holding ↑ or ↓ reads the details of the first and last commits only, instead of every commit
  passed ([#7](https://github.com/suiXz/fluxio/issues/7)).
- Commit circles of the first lane stay centered on their line when the graph has many lanes
  ([#41](https://github.com/suiXz/fluxio/issues/41)).

## [0.6.0] - 2026-12-07

### Added

- Several repositories in one window, one per tab. Each tab keeps its selection, its open diff and
  its panels. The folder button at the left of the tabs opens a repository.
- ⌘T, *File > New Tab* or the + button opens a tab with the recent repositories.
- ⌃Tab and ⌃⇧Tab go through the tabs; ⌘1 to ⌘8 show a tab by its position, ⌘9 the last one.

### Changed

- ⌘O opens the repository in a new tab instead of a new window, or shows its tab when it is already
  open.
- ⌘W closes the tab, and the window with its last tab; ⇧⌘W closes the window.

### Fixed

- Long paths of recent repositories are cut at their start, so the name of the repository stays
  visible.

## [0.5.0] - 2026-12-07

### Added

- File history: right click a changed file and choose *File History*, or use *History* above a
  diff. The side panel lists the commits that changed the file, following its renames; a click
  opens the diff of the file in that commit.
- Blame: the whole file with the SHA, date and author of each block of lines, from *Blame* above a
  diff or the right-click menu of a file. A click in the margin selects the commit.
- Scrollbars on every long list; they follow the macOS setting and can be dragged.
- *Copy Path* in the right-click menu of a changed file.

### Fixed

- A long commit message scrolls instead of pushing the changed files out of view.
- Long paths are cut at their start, so file names and line counts stay visible.

## [0.4.0] - 2026-12-06

### Added

- Side-by-side diff: a switch above the diff shows the old and new versions in two columns.
  Facing lines mark the words that changed. The choice is remembered between launches.
- Compare two commits: select one, then right click another and choose *Compare with …*. The
  panel lists every file changed between them; ⇄ swaps the direction, ✕ or Esc closes it.
- Compare a branch or tag with the current branch, from its right-click menu in the side panel.
- A file of a comparison opens its diff between the two commits, unified or side by side.
- Syntax highlighting for 22 more languages: Astro, C, C++, C#, CMake, diff, EJS, Elixir, ERB, Go,
  GraphQL, Java, Kotlin, Lua, Make, Protobuf, Python, Ruby, Scala, Svelte, Swift and Zig. Vue, XML
  and SVG files are highlighted as HTML.

### Changed

- Diffs with many hunks are highlighted faster: the highlighter is kept from one hunk to the next.
- `make install` lets macOS compress the app on disk: about 20 MB, even with the new languages.

### Fixed

- PHP hunks that do not contain the opening `<?php` tag are now highlighted.
- TSX files are fully highlighted, and so is a Markdown heading on the last line of a hunk.
- Moving to the next or previous hunk now brings its header to the top of the diff, instead of
  only scrolling it into view.

## [0.3.0] - 2026-12-06

### Added

- Light, dark or system theme in Settings (⌘,). *System* follows macOS, also when its appearance
  changes while Fluxio is open; lanes get a darker palette on a light background and diff colors
  follow the theme.
- Filter the graph: right click a branch or tag in the side panel to hide it or to show only it.
  A line above the graph counts the hidden refs, with *Show All*.
- Right click on a commit to copy its full or short SHA, its summary, or the name of a branch or
  tag on that row.
- ↑ / ↓ in the search field move between matches ([#6](https://github.com/suiXz/fluxio/issues/6)).

### Changed

- Fluxio now follows the macOS appearance by default instead of always being dark.
- The README shows Fluxio in both themes.

### Fixed

- With a theme different from macOS, the title bar now matches the chosen theme.

## [0.2.1] - 2026-12-06

### Fixed

- A failed refresh keeps the history on screen and shows the error in a banner, instead of
  replacing the whole view ([#4](https://github.com/suiXz/fluxio/issues/4)).
- Opening a subfolder of a repository remembers the repository root, so it is no longer listed
  twice in recent repositories ([#8](https://github.com/suiXz/fluxio/issues/8)).
- Every recent repository can be removed from the welcome screen, including a folder that is no
  longer a Git repository ([#3](https://github.com/suiXz/fluxio/issues/3)).
- ⌘O and *File > Open Repository…* work when the Settings window is in front
  ([#12](https://github.com/suiXz/fluxio/issues/12)).
- The README explains that a new language must be listed in `Language::ALL`
  ([#11](https://github.com/suiXz/fluxio/issues/11)); a test that changes the working directory now
  runs in its own process ([#9](https://github.com/suiXz/fluxio/issues/9)).

## [0.2.0] - 2026-12-06

### Added

- The interface is now in English by default, with French available.
- A Settings window (⌘, or *Fluxio > Settings…*) to choose the interface language. The change
  applies at once to the menus and every open window, and is remembered between launches.
- Dates follow the language: "5 min ago", "Jan 5, 2026" in English; "il y a 5 min", "05/01/2026"
  in French.
- A *Translations* section in the README explains how to add a language.

## [0.1.0] - 2026-12-06

First public version.

### Added

- Commit graph with colored lanes, merges, octopus merges and orphan branches.
- Branch and tag column; stashes drawn as dashed boxes linked to their commit.
- Side panel with branches in folders, remotes, stashes and tags, with a filter.
- Commit details and a diff viewer with syntax highlighting and hunk navigation.
- Search by message, author, email or hash.
- Optional Author, Date and SHA columns, zoom, and live refresh when the repository changes.

[1.5.1]: https://github.com/suiXz/fluxio/compare/v1.5.0...v1.5.1
[1.5.0]: https://github.com/suiXz/fluxio/compare/v1.4.1...v1.5.0
[1.4.1]: https://github.com/suiXz/fluxio/compare/v1.4.0...v1.4.1
[1.4.0]: https://github.com/suiXz/fluxio/compare/v1.3.0...v1.4.0
[1.3.0]: https://github.com/suiXz/fluxio/compare/v1.2.0...v1.3.0
[1.2.0]: https://github.com/suiXz/fluxio/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/suiXz/fluxio/compare/v1.0.1...v1.1.0
[1.0.1]: https://github.com/suiXz/fluxio/compare/v1.0.0...v1.0.1
[1.0.0]: https://github.com/suiXz/fluxio/compare/v0.27.0...v1.0.0
[0.27.0]: https://github.com/suiXz/fluxio/compare/v0.26.0...v0.27.0
[0.26.0]: https://github.com/suiXz/fluxio/compare/v0.25.0...v0.26.0
[0.25.0]: https://github.com/suiXz/fluxio/compare/v0.24.0...v0.25.0
[0.24.0]: https://github.com/suiXz/fluxio/compare/v0.23.0...v0.24.0
[0.23.0]: https://github.com/suiXz/fluxio/compare/v0.22.0...v0.23.0
[0.22.0]: https://github.com/suiXz/fluxio/compare/v0.21.0...v0.22.0
[0.21.0]: https://github.com/suiXz/fluxio/compare/v0.20.0...v0.21.0
[0.20.0]: https://github.com/suiXz/fluxio/compare/v0.19.0...v0.20.0
[0.19.0]: https://github.com/suiXz/fluxio/compare/v0.18.0...v0.19.0
[0.18.0]: https://github.com/suiXz/fluxio/compare/v0.17.0...v0.18.0
[0.17.0]: https://github.com/suiXz/fluxio/compare/v0.16.0...v0.17.0
[0.16.0]: https://github.com/suiXz/fluxio/compare/v0.15.0...v0.16.0
[0.15.0]: https://github.com/suiXz/fluxio/compare/v0.14.0...v0.15.0
[0.14.0]: https://github.com/suiXz/fluxio/compare/v0.13.0...v0.14.0
[0.13.0]: https://github.com/suiXz/fluxio/compare/v0.12.0...v0.13.0
[0.12.0]: https://github.com/suiXz/fluxio/compare/v0.11.0...v0.12.0
[0.11.0]: https://github.com/suiXz/fluxio/compare/v0.10.0...v0.11.0
[0.10.0]: https://github.com/suiXz/fluxio/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/suiXz/fluxio/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/suiXz/fluxio/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/suiXz/fluxio/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/suiXz/fluxio/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/suiXz/fluxio/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/suiXz/fluxio/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/suiXz/fluxio/compare/v0.2.1...v0.3.0
[0.2.1]: https://github.com/suiXz/fluxio/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/suiXz/fluxio/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/suiXz/fluxio/releases/tag/v0.1.0
