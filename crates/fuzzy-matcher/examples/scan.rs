//! Tiny smoke example to keep the README's snippet honest.
use fuzzy_matcher::{Matcher, MatcherOptions};

fn main() {
    let m = Matcher::new("'main rs$", MatcherOptions::default());
    let lines = ["src/main.rs", "src/lib.rs", "tests/main.go"];
    let hits = m.scan_par(&lines);
    for (idx, hit) in hits {
        println!("score={} -> {}", hit.score, lines[idx]);
    }
}
