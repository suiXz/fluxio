# The commit graph

This document explains how Fluxio goes from a list of commits to the drawing of the graph. Comments
in the code are one line long: the reasoning is here.

The work is done in three steps, each in its own file and tested on its own.

| Step | File | Input → output |
|---|---|---|
| 1. Display order | `crates/fluxio-core/src/history.rs` | commits in any order → ordered commits |
| 2. Lanes | `crates/fluxio-core/src/graph/layout.rs` | ordered commits → one `GraphRow` per row |
| 2 bis. Lanes kept small | `crates/fluxio-core/src/graph/compact.rs` | ordered commits → a `Graph`, which gives the rows on screen |
| 3. Lines | `crates/fluxio-app/src/model/geometry.rs` | one `GraphRow` → strokes to draw |

## 1. Display order

Two rules, in this order:

1. a child always comes **before** its parents;
2. when several commits are possible, the most recent one (by committer date) goes first; if the
   dates are equal, the one with the smallest hash.

This is what `git log --date-order` does. Branches are therefore mixed by date, instead of being
shown one after the other.

Technique: Kahn's algorithm, with a priority queue (a heap) sorted by date.

### The most recent commits first

Reading hundreds of thousands of commits takes seconds. When git keeps an index of them (its file
`commit-graph`), Fluxio reads the parents and the dates there, all at once.

Fluxio writes that file only when the user asks (`crates/fluxio-app/src/ui/commit_graph.rs`). It offers to do so once for a
repository, when more than 100,000 commits are not in it.

Otherwise the walk (`crates/fluxio-git/src/walk.rs`) goes down from the refs, the most recent commits
first. After a short while, it gives the top half of what it has read, in display order, and goes on.
The window shows that part, then replaces it with the whole. Three things keep the rows in place:

- the order depends only on the commits, not on when they were read: hence the hashes at equal dates;
- only half of what was read is shown: the last commits read could still move, if a child with an old
  date turned up later;
- the lanes kept for HEAD and for the pinned branch are kept even when their commits are still to come.

What counts the commits of a branch, or needs to know whether a commit is pushed, waits for the rest
(`waits_for_history` in `crates/fluxio-app/src/ui/incomplete.rs`).

## 2. Lanes

A **lane** is a column of the graph. Commits are read from top to bottom, and each lane "expects" one
commit: the parent of the last commit that was placed in it or that opened it.

For each commit:

1. **Placing the node.** If lanes expect the commit, it takes the leftmost one. Otherwise it is the
   tip of a branch: it takes the lane of HEAD if its first parent is HEAD's commit, or else the first
   free lane, or a new one on the right.
2. **Lanes that join it.** The other lanes that expected it end on it (`ToNode` segment) and become
   free.
3. **Parents.**
   - The first parent goes on in the lane of the node.
   - Each extra parent (a merge) joins the lane that already expects it, if there is one. Otherwise it
     takes a free lane or opens a new one. Both are a `FromNode` segment.

Six rules settle how it looks:

- **The current branch stays in a straight line on the left.** Lane 0 is kept for HEAD's commit from
  the start. Nothing is drawn in it until that commit, or one that sits on it, is reached.
- **What sits on HEAD takes its lane.** A tip whose first parent is HEAD's commit (the uncommitted
  changes or the latest stash, typically) goes in the lane of HEAD, just above it.
- **A pinned branch goes before HEAD.** It has lane 0, and HEAD has the next one. Other tips that sit
  on the pinned commit do not take its lane, unless it is also HEAD's commit.
- **A lane that ends can be used again from the next row only.** Otherwise a line that ends and a line
  that starts would share the same point, and the drawing would be ambiguous.
- **The lane of a root waits for one more row.** A commit without parents (the first one of an orphan
  branch, for example) ends its lane. An unrelated commit right below would look like its parent, so
  the lane stays empty on the next row.
- **A missing parent** (in a shallow clone) leaves its lane open down to the bottom, without an error.

Example, as the tests draw it in ASCII (`*` = node, `'` = a lane joins the node, `.` = a lane leaves
for a parent):

```
*-.  m      m merges f: a lane opens on the right for f
| *  f      lane 0 expects b and passes through
*-'  b      the lane of f joins b
*    a
```

### Kept small

A row of a wide history has hundreds of segments: kept for every commit, they took most of the memory
(1 GB for 350,000 commits). `Graph` keeps only a few numbers for each commit instead:

- its **parents**, as row numbers; a parent that the history lacks has a number past the last row;
- its **lane**.

It also keeps the state of the lanes every 256 rows. To draw some rows, it starts again from the state
just above them and lays them out once more, with the same code (`GraphBuilder`): the result is the
same as in one go, and takes less than a millisecond. The list asks only for the rows on screen.

### Colors

The color comes from the **number of the lane**. Each theme has its own ten colors, for light and for
dark (`LaneColors` in `crates/fluxio-app/src/model/skin.rs`), and they start again after the tenth.
Neighbors have distinct hues, so that two lanes side by side are easy to tell apart. A color is stable
as long as the order of the branches does not change. If a new commit moves a branch ahead of another
one, the two swap their lanes, and so their colors.

## 3. Lines

Each row is drawn on its own. The height of a row and the width of a lane depend on the theme
(`commit_row` and `lane_width` in `skin.rs`) and follow the zoom. The axis of a lane is in the middle
of its column (`lane_x`).

| Part of the row | Stroke |
|---|---|
| Line into the node (`has_incoming`) | from the top to the node |
| Lane that passes (`Through`) | vertical, from top to bottom |
| Lane that joins the node (`ToNode`) | goes down its lane, turns and runs horizontally to the node |
| Extra parent (`FromNode`) | leaves the node horizontally, turns and goes down its lane |
| Line out of the node (`has_outgoing`) | from the node to the bottom |

Lines turn with rounded corners, never diagonally. Each stroke has the color of the lane it follows
vertically. The link from a stash to the commit it was made on is dotted.

When the column is too narrow for every lane, the nodes of those that do not fit are piled up at its
right edge, and no line goes further (`crates/fluxio-app/src/model/graph_column.rs`).
