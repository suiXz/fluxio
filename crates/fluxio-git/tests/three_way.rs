use std::time::Instant;

use fluxio_core::{ChunkKind, ThreeWay};
use fluxio_git::three_way::three_way;

fn kinds(t: &ThreeWay) -> Vec<ChunkKind> {
    t.chunks.iter().map(|c| c.kind).collect()
}

/// Every version is the lines of its chunks, in order, without a gap.
fn assert_covers(t: &ThreeWay) {
    let (mut base, mut ours, mut theirs) = (0, 0, 0);
    for chunk in &t.chunks {
        assert_eq!(
            (chunk.base.start, chunk.ours.start, chunk.theirs.start),
            (base, ours, theirs),
            "{chunk:?}"
        );
        (base, ours, theirs) = (chunk.base.end, chunk.ours.end, chunk.theirs.end);
    }
    assert_eq!(
        (base, ours, theirs),
        (t.base.len(), t.ours.len(), t.theirs.len())
    );
}

#[test]
fn separate_changes_merge_alone() {
    let t = three_way("a\nb\nc\n", "A\nb\nc\n", "a\nb\nC\n");
    use ChunkKind::*;
    assert_eq!(kinds(&t), [Ours, Same, Theirs]);
    assert_covers(&t);
}

#[test]
fn the_same_change_on_both_sides_is_no_conflict() {
    let t = three_way("a\nb\nc\n", "a\nX\nc\n", "a\nX\nc\n");
    use ChunkKind::*;
    assert_eq!(kinds(&t), [Same, Both, Same]);
}

#[test]
fn different_changes_to_one_line_conflict() {
    let t = three_way("a\nb\nc\n", "a\nB1\nc\n", "a\nB2\nc\n");
    use ChunkKind::*;
    assert_eq!(kinds(&t), [Same, Conflict, Same]);
    let conflict = &t.chunks[1];
    assert_eq!(
        (conflict.ours.clone(), conflict.theirs.clone()),
        (1..2, 1..2)
    );
    assert_eq!(t.ours[1], "B1\n");
}

#[test]
fn both_adding_at_the_end_conflict() {
    let t = three_way("a\n", "a\nx\n", "a\ny\n");
    use ChunkKind::*;
    assert_eq!(kinds(&t), [Same, Conflict]);
    assert_eq!(t.chunks[1].base, 1..1);
    assert_covers(&t);
}

#[test]
fn changes_next_to_each_other_conflict() {
    // One side changes b, the other c: they touch, so git asks too.
    let t = three_way("a\nb\nc\nd\n", "a\nB\nc\nd\n", "a\nb\nC\nd\n");
    assert!(kinds(&t).contains(&ChunkKind::Conflict), "{:?}", kinds(&t));
    assert_covers(&t);
}

#[test]
fn line_endings_are_kept() {
    let (base, ours, theirs) = ("a\r\nb\r\n", "a\r\nB\r\nend", "z\r\na\r\nb\r\n");
    let t = three_way(base, ours, theirs);
    assert_eq!(t.base.concat(), base);
    assert_eq!(t.ours.concat(), ours);
    assert_eq!(t.theirs.concat(), theirs);
    assert_covers(&t);
}

#[test]
fn chunks_cover_every_line_in_order() {
    // Small files built from a few lines, every way.
    let lines = ["a\n", "b\n", "c\n", "x\n"];
    let pick = |n: usize| -> String {
        (0..4)
            .filter(|i| n & (1 << i) != 0)
            .map(|i| lines[i])
            .collect()
    };
    for (b, o, t) in
        (0..16).flat_map(|b| (0..16).flat_map(move |o| (0..16).map(move |t| (b, o, t))))
    {
        let three = three_way(&pick(b), &pick(o), &pick(t));
        assert_covers(&three);
        for chunk in &three.chunks {
            let side =
                |lines: &[String], range: &std::ops::Range<usize>| lines[range.clone()].concat();
            let (base, ours, theirs) = (
                side(&three.base, &chunk.base),
                side(&three.ours, &chunk.ours),
                side(&three.theirs, &chunk.theirs),
            );
            match chunk.kind {
                ChunkKind::Same => assert!(base == ours && ours == theirs, "{chunk:?}"),
                ChunkKind::Ours => assert!(theirs == base && ours != base, "{chunk:?}"),
                ChunkKind::Theirs => assert!(ours == base && theirs != base, "{chunk:?}"),
                ChunkKind::Both => assert!(ours == theirs && ours != base, "{chunk:?}"),
                ChunkKind::Conflict => assert!(ours != theirs, "{chunk:?}"),
            }
        }
    }
}

#[test]
fn a_large_file_is_split_quickly() {
    let base: String = (0..20_000).map(|i| format!("line {i}\n")).collect();
    let change = |every: usize, mark: &str| -> String {
        (0..20_000)
            .map(|i| match i % 100 == every {
                true => format!("line {i} {mark}\n"),
                false => format!("line {i}\n"),
            })
            .collect()
    };
    let start = Instant::now();
    let t = three_way(&base, &change(10, "ours"), &change(60, "theirs"));
    assert!(start.elapsed().as_secs_f32() < 1.0, "{:?}", start.elapsed());
    assert_eq!(
        t.chunks
            .iter()
            .filter(|c| c.kind == ChunkKind::Conflict)
            .count(),
        0
    );
    assert_covers(&t);
}

#[test]
fn lines_both_sides_share_at_the_edges_stay_out_of_the_conflict() {
    // Like git: a file both added, the same first and last lines.
    let t = three_way("", "a\nmine\nc\n", "a\ntheirs\nc\n");
    use ChunkKind::*;
    assert_eq!(kinds(&t), [Both, Conflict, Both]);
    let conflict = &t.chunks[1];
    assert_eq!(t.ours[conflict.ours.clone()], ["mine\n"]);
    assert_eq!(t.theirs[conflict.theirs.clone()], ["theirs\n"]);
    assert_covers(&t);
}
