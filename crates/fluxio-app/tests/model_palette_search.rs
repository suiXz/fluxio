use std::time::{Duration, Instant};

use fluxio_app::model::palette_search::{Rank, SHOWN, Target, arrange, search, shown};

fn targets(labels: &[&str]) -> Vec<Target> {
    labels.iter().map(|label| Target::new(*label)).collect()
}

/// Labels found, best first, with the letters found between brackets.
fn found(items: &[Target], query: &str) -> Vec<String> {
    let marked = |i: usize, letters: &[std::ops::Range<usize>]| {
        let label = items[i].label();
        let (mut text, mut end) = (String::new(), 0);
        for range in letters {
            text += &format!("{}[{}]", &label[end..range.start], &label[range.clone()]);
            end = range.end;
        }
        text + &label[end..]
    };
    let results = search(items, query);
    let lines = results.found.iter().map(|f| marked(f.index, &f.letters));
    lines.collect()
}

#[test]
fn accents_and_case_do_not_count() {
    let items = targets(&["Réglages…", "Zoom"]);
    assert_eq!(found(&items, "reglages"), ["[Réglages]…"]);
    assert_eq!(found(&items, "RÉG"), ["[Rég]lages…"]);
}

#[test]
fn a_decomposed_accent_is_marked_with_its_letter() {
    let items = targets(&["src/e\u{301}te\u{301}.rs"]);
    assert_eq!(found(&items, "été"), ["src/[e\u{301}te\u{301}].rs"]);
}

#[test]
fn every_word_is_needed_in_any_order() {
    let items = targets(&["src/login/form.rs", "src/login/mod.rs"]);
    assert_eq!(found(&items, "form log"), ["src/[log]in/[form].rs"]);
}

#[test]
fn the_start_of_the_name_goes_before_a_word_then_the_middle() {
    let items = targets(&["src/blog.rs", "src/login/mod.rs", "tests/login.rs"]);
    assert_eq!(
        found(&items, "log"),
        ["tests/[log]in.rs", "src/[log]in/mod.rs", "src/b[log].rs"]
    );
}

#[test]
fn the_shortest_goes_first_when_equal() {
    let items = targets(&["feat/login-ui", "feat/login"]);
    assert_eq!(found(&items, "login"), ["feat/[login]", "feat/[login]-ui"]);
}

#[test]
fn letters_in_order_are_enough_when_no_word_fits() {
    let items = targets(&["feat/login-ui", "main"]);
    assert_eq!(found(&items, "flui"), ["[f]eat/[l]ogin-[ui]"]);
    assert_eq!(search(&items, "flui").found[0].rank, Rank::Scattered);
    let items = targets(&["feat/login", "f-login"]);
    assert_eq!(found(&items, "f-l"), ["[f-l]ogin"]);
}

#[test]
fn the_other_name_is_found_without_marks() {
    let items = [Target::new("Réglages…").or("Settings…")];
    assert_eq!(found(&items, "settings"), ["Réglages…"]);
    assert_eq!(search(&items, "settings").found[0].rank, Rank::Start);
}

#[test]
fn a_disabled_line_goes_after_the_others() {
    let items = [Target::new("Pop").disabled(true), Target::new("Stash pop")];
    assert_eq!(found(&items, "pop"), ["Stash [pop]", "[Pop]"]);
}

#[test]
fn an_empty_query_keeps_everything_in_order() {
    let items = targets(&["Push", "Pull"]);
    assert_eq!(found(&items, "  "), ["Push", "Pull"]);
}

#[test]
fn the_group_with_the_best_line_goes_first() {
    let actions = targets(&["Afficher le reflog"]);
    let branches = targets(&["feat/login"]);
    let groups = vec![search(&actions, "log"), search(&branches, "log")];
    assert_eq!(arrange(&groups), [1, 0]);
    let groups = vec![search(&branches, "log"), search(&branches, "log")];
    assert_eq!(arrange(&groups), [0, 1]);
}

#[test]
fn scattered_letters_only_show_when_no_group_has_better() {
    let actions = targets(&["Tout indexer"]);
    let branches = targets(&["feat/tin"]);
    let groups = vec![search(&actions, "tin"), search(&branches, "tin")];
    assert_eq!(arrange(&groups), [1]);
    let groups = vec![search(&actions, "tidx"), search(&branches, "tidx")];
    assert_eq!(arrange(&groups), [0]);
}

#[test]
fn a_group_of_disabled_lines_goes_last() {
    let actions = [Target::new("Pop").disabled(true)];
    let files = targets(&["src/hippopotame.rs"]);
    let groups = vec![search(&actions, "pop"), search(&files, "pop")];
    assert_eq!(arrange(&groups), [1, 0]);
}

#[test]
fn a_group_is_cut_with_a_line_for_the_rest() {
    assert_eq!(shown(SHOWN, false), (SHOWN, 0));
    assert_eq!(shown(17, false), (SHOWN, 12));
    assert_eq!(shown(17, true), (17, 0));
}

#[test]
fn many_results_are_counted_but_not_all_kept() {
    let labels: Vec<String> = (0..1000).map(|i| format!("file{i:04}.rs")).collect();
    let items: Vec<Target> = labels.iter().map(|l| Target::new(l.as_str())).collect();
    let results = search(&items, "file");
    assert_eq!(results.total, 1000);
    assert!(results.found.len() < 1000);
    assert_eq!(items[results.found[0].index].label(), "file0000.rs");
}

/// Run with `cargo test --release -p fluxio-app --test model_palette_search -- --ignored --nocapture`.
#[test]
#[ignore]
fn a_letter_answers_fast_on_100_000_files() {
    let label = |i: usize| format!("crates/module{}/src/deep/part{}/file{i}.rs", i % 97, i % 13);
    let items: Vec<Target> = (0..100_000).map(|i| Target::new(label(i))).collect();
    for query in ["f", "file12", "module9 file", "mdfl9", "zzzz"] {
        let start = Instant::now();
        let total = search(&items, query).total;
        let took = start.elapsed();
        println!("{query}: {total} in {took:?}");
        assert!(took < Duration::from_millis(50));
    }
}

#[test]
fn a_path_typed_from_its_start_comes_before_a_sentence_about_it() {
    let sentence = |label: &str| vec![Target::new(label).sentence()];
    let (action, branch) = (
        sentence("Merge into topic/b…"),
        vec![Target::new("topic/b")],
    );
    for typed in ["topic/b", "b"] {
        let results = [search(&action, typed), search(&branch, typed)];
        assert_eq!(arrange(&results), [1, 0], "{typed}");
    }
    // A folder alone is not the name.
    assert_eq!(search(&branch, "topic").found[0].rank, Rank::Word);
}
