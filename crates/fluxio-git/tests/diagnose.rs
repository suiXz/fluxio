//! What the system says of a repository that is only read. Never merged.
mod common;

use std::sync::mpsc;
use std::time::{Duration, Instant};

use common::{git, make_demo};
use fluxio_core::{ChangeArea, RepositoryReader};
use fluxio_git::GixRepository;
use notify_debouncer_mini::notify::{self, RecursiveMode, Watcher};

fn drain(rx: &mpsc::Receiver<notify::Result<notify::Event>>, what: &str, start: Instant) {
    println!("== {what} at {} ms", start.elapsed().as_millis());
    while let Ok(event) = rx.recv_timeout(Duration::from_millis(900)) {
        match event {
            Ok(event) if event.kind.is_access() => {}
            Ok(event) => println!(
                "   {:>6} ms {:?} {:?}",
                start.elapsed().as_millis(),
                event.kind,
                event.paths
            ),
            Err(error) => println!("   {error:?}"),
        }
    }
}

#[test]
fn what_is_said() {
    for round in 0..3 {
        println!("#### round {round}");
        let dir = tempfile::tempdir().unwrap();
        let demo = make_demo(dir.path());
        std::fs::create_dir_all(demo.join("src")).unwrap();
        std::fs::write(demo.join("src/new.txt"), "hello\n").unwrap();
        std::fs::write(demo.join("README.md"), "changed\n").unwrap();
        let demo = std::fs::canonicalize(&demo).unwrap();
        let repo = GixRepository::open(&demo).unwrap();
        let start = Instant::now();
        let (tx, rx) = mpsc::channel();
        let mut watcher = notify::recommended_watcher(move |event| {
            let _ = tx.send(event);
        })
        .unwrap();
        watcher.watch(&demo, RecursiveMode::Recursive).unwrap();
        drain(&rx, "watching", start);
        for again in 0..2 {
            let commits = repo.commits().unwrap();
            drain(&rx, &format!("{again} commits read"), start);
            repo.refs().unwrap();
            drain(&rx, &format!("{again} refs read"), start);
            repo.commit_details(&commits[0].id).unwrap();
            drain(&rx, &format!("{again} details read"), start);
            let changes = repo.working_changes().unwrap();
            drain(&rx, &format!("{again} working changes read"), start);
            for change in &changes.unstaged {
                repo.working_file_diff(ChangeArea::Unstaged, &change.path)
                    .unwrap();
                drain(&rx, &format!("{again} diff of {} read", change.path), start);
            }
        }
        std::fs::write(demo.join("src/new.txt"), "again\n").unwrap();
        drain(&rx, "a file saved", start);
        repo.working_changes().unwrap();
        drain(&rx, "working changes read", start);
        std::fs::write(demo.join("src/other.txt"), "other\n").unwrap();
        drain(&rx, "a file made", start);
        repo.working_changes().unwrap();
        drain(&rx, "working changes read", start);
        repo.working_changes().unwrap();
        drain(&rx, "working changes read again", start);
        git(&demo, &["add", "src/other.txt"]);
        drain(&rx, "a file staged", start);
        repo.working_changes().unwrap();
        drain(&rx, "working changes read", start);
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(outside.join("deep")).unwrap();
        std::fs::write(outside.join("deep/a.txt"), "a\n").unwrap();
        std::fs::rename(&outside, demo.join("moved")).unwrap();
        drain(&rx, "a folder moved in", start);
        repo.working_changes().unwrap();
        drain(&rx, "working changes read", start);
    }
}
