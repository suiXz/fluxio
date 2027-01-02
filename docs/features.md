# Everything Fluxio does

The shortcuts here are those of a Mac: on Linux and Windows, ⌘ is Ctrl and ⌥ is Alt. They are all in
[Keyboard shortcuts](shortcuts.md).

[Repositories](#repositories) · [Graph and history](#graph-and-history) · [Commit](#commit) ·
[Diffs and files](#diffs-and-files) · [Branches and tags](#branches-and-tags) · [Servers](#servers) ·
[Merge, rebase, conflicts](#merge-rebase-and-conflicts) · [Undo](#undo) · [Stashes](#stashes) ·
[Worktrees and submodules](#worktrees-and-submodules) · [Git hooks and Git LFS](#git-hooks-and-git-lfs) ·
[The window](#the-window)

## Repositories

- Several repositories in one window, one per tab. Drag the tabs to reorder them, and find them again at the
  next launch. Favorites stay above the recent ones.
- Clone in its own tab, with its progress and a clean stop. Start an empty repository, or make one of a
  plain folder.
- For a large repository, clone only the last commits, or let the old files come when you open them, and
  choose which folders are on your disk. A history of hundreds of thousands of commits opens in less than a
  second. Fluxio offers to create a Git commit-graph there, to show it all
  at once.
- Profiles: who signs your commits and which SSH key connects you, by repository or by folder.

## Graph and history

- Commit graph with colored lanes, merges, octopus merges and orphan branches. The branch under the pointer
  stands out, and one can be pinned to the left.
- Branches and tags beside their commit; icons tell those on this computer from those on a remote. Hide
  some, or show only one: remembered for each repository.
- Search (⌘F) by message, author or hash as you type, by a text the commits add or remove, or by file, with
  filters on author, dates, folder and current branch.
- Select several commits with ⌘ click or ⇧ click, which follows the branch: cherry-pick, revert, squash,
  fixup or drop them in one go, copy their SHAs, or compare two of them.
- Commit details: author, parents, signature, changed files, or all the files of the commit.
- Git reflog: where HEAD or a branch has been, with the commits no branch holds any more, and how to get them back.
- Windows over the graph, such as reset or merge, move by their title to show the commits behind.
- Optional Author, Date and SHA columns, resized by dragging their edge.

## Commit

- Stage, unstage or discard files, hunks or single lines. Choose several files with ⌘ click or ⇧ click.
- Commit, amend, or commit and push in one go (⇧⌘↵).
- Sign commits with an SSH or a GPG key.
- Start messages from a template, for one repository or for all.
- Ignore a new file, the files of its kind or its folder (right click).

## Diffs and files

- Syntax highlighting for more than 30 languages, unified or side by side with the changed words marked.
  Wrap long lines, or show the whole file.
- Images: before and after, side by side or one over the other.
- Find in a diff or a blame (⌘F), in the lines shown or in the whole file.
- Copy text from a diff or a blame, without the line numbers and the + and − signs.
- Compare two commits, a branch with the current one, or a commit with your uncommitted changes.
- File history, following renames, and blame.
- Edit a file in Fluxio, or open it in your editor. Open diffs and conflicts in another application.
- Take a file as it was in a commit, or save a copy of it.
- Export commits or changes as a patch, and apply one.

## Branches and tags

- Double click to check out a branch. Create, rename, or delete one, or several at once, after seeing the
  commits that only they keep.
- Double click on any commit to check it out: on a branch that is there, on a new one, or on none just to
  look. The graph then marks HEAD next to the names there, and the toolbar leads back to your branch.
- Drag a branch onto another one to merge, rebase or push. Fluxio says first whether to expect a conflict.
- Put the current branch back on any commit, as with `git reset --soft`, `--mixed`, `--keep` or `--hard`,
  which lists the files it erases.
- Tags, annotated or lightweight: create, push, check out, delete here and on a remote.
- Git flow: start and finish a feature, a release or a hotfix.

## Servers

- Fetch from one remote or all of them. Pull by merge, fast-forward only or rebase, chosen for each repository.
  A rebase asks before it undoes a merge that you have not pushed, and can keep it. It also says when a change made by hand
  in a merge would be lost.
- Push any branch, and choose where it goes. A force push uses a lease and first lists the commits the server
  would lose.
- Add, rename, change or remove a remote. Delete a branch on its remote, with *Undo*.
- When a server asks, a card takes the user name and the token, or the passphrase of an SSH key, or shows the
  fingerprint of a new server. The keychain of the system can keep them.
- Create an SSH key and see the ones you have.

## Merge, rebase and conflicts

- Merge with a fast-forward, a merge commit or a single commit (squash).
- Cherry-pick and revert, one commit or several.
- Revert a hunk or a few lines of an older commit, from its diff. They land in *Unstaged*, and Fluxio finds them
  again when the file has moved on or changed name.
- Interactive rebase without a text editor: reorder the commits by dragging, and pick, reword, edit, squash,
  fixup or drop each one. The plan warns about commits already pushed, says which commit would stop on a
  conflict before anything runs, and lists the commits that will be left.
- Move a commit up or down from the graph. It is tried out first, and nothing changes when there would be a conflict.
- Go back before an older rebase of the current branch, found in the reflog, with the commits made since.
- When there are conflicts, a banner to continue, skip or abort, and an editor on three columns: your work,
  the result and what comes in, linked by bands of color, with arrows between them to take each side.
  A change that Fluxio merged by itself can be taken out and put back.
- In a conflict of several lines, the number of a line takes it, from one side or both. The file as it was
  before both changes shows in place of the result.
- The wand resolves the simple conflicts, where both sides change different words. The words each side
  brings are highlighted, and nothing is saved before you have read the result.
- *Take All* gives a side for every conflict left, or the whole file as this side has it.
- Every file in conflict in one list: take a side for a whole file, or for several at once. A resolved
  file can be put back in conflict until the merge is committed.

## Undo

- *Undo* takes back a commit, an amend, a checkout, a cherry-pick, a revert, a merge, a rebase, a reset, a
  discard, a branch deleted or a stash dropped. *Redo* does it again.
- When a cherry-pick, a revert or a merge was already pushed, a revert is made instead.

## Stashes

- Stash everything or only some files, then pop, apply, rename or drop. Stashes show in the graph, linked to
  the commit they were made on.
- Take some files out of a stash, which stays.

## Worktrees and submodules

- Worktrees: open each one in its tab, create, lock or delete one, and clean up those whose folder is gone.
- Submodules: see what each one needs, initialize, update, add or remove one, and read its changes as the
  commits it gained or lost.

## Git hooks and Git LFS

- See, add, try, change or turn off the hooks of a repository, and pass over them once. A hook that comes with
  a repository never runs until you turn it on.
- Git LFS: choose the files it keeps, and see the progress of large files.

## The window

- Command palette (⌘P): one field for every action, the branches, the tags and the files.
- Terminals under the graph (⌃`), in the folder of the repository. The graph follows what you do there.
- Three themes, *Lagon*, *Galet* and *Récif*, each in light and dark. Zoom with ⌘= and ⌘−.
- English and French. Settings (⌘,) apply at once.
