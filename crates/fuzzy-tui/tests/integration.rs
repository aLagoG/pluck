//! Integration tests that drive the compiled `fuzzy-tui` binary as
//! a subprocess and assert on stdout / stderr / exit code. Catches
//! issues the unit tests can't see — option parsing wiring,
//! end-to-end exit codes, env-var overrides, output formatting.

use assert_cmd::Command;
use predicates::prelude::*;

/// Get a Command pre-pointed at our binary.
fn fuzzy_tui() -> Command {
    Command::cargo_bin("fuzzy-tui").expect("binary built")
}

#[test]
fn filter_happy_path() {
    fuzzy_tui()
        .args(["--filter", "ban"])
        .write_stdin("apple\nbanana\nbarley\n")
        .assert()
        .success()
        .stdout(predicate::str::contains("banana"));
}

#[test]
fn filter_no_match_exits_one() {
    fuzzy_tui()
        .args(["--filter", "zzz"])
        .write_stdin("apple\nbanana\n")
        .assert()
        .code(1)
        .stdout("");
}

#[test]
fn filter_score_prefix_when_show_score() {
    fuzzy_tui()
        .args(["--filter", "foo", "--show-score"])
        .write_stdin("foobar\nfoozz\n")
        .assert()
        .success()
        .stdout(predicate::str::is_match(r"^\d+\tfoo").unwrap());
}

#[test]
fn read0_print0_round_trip() {
    let stdin = b"alpha\0beta has space\0gamma\0".to_vec();
    fuzzy_tui()
        .args(["--filter", "be", "--read0", "--print0"])
        .write_stdin(stdin)
        .assert()
        .success()
        // Output should contain a NUL after the matched line.
        .stdout(predicates::function::function(|out: &[u8]| {
            out.contains(&0u8)
                && out.windows(b"beta has space".len())
                    .any(|w| w == b"beta has space")
        }));
}

#[test]
fn tac_reverses_input() {
    fuzzy_tui()
        .args(["--filter", "", "--tac", "--no-sort"])
        .write_stdin("one\ntwo\nthree\n")
        .assert()
        .success()
        .stdout("three\ntwo\none\n");
}

#[test]
fn version_flag_prints_something() {
    fuzzy_tui()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::contains("fuzzy-tui"));
}

#[test]
fn help_flag_prints_usage() {
    fuzzy_tui()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("--filter"));
}

#[test]
fn env_default_opts_applied() {
    // FUZZY_TUI_DEFAULT_OPTS injects --show-score before our explicit
    // --filter flag — the score prefix in stdout proves it took effect.
    fuzzy_tui()
        .env("FUZZY_TUI_DEFAULT_OPTS", "--show-score")
        .args(["--filter", "foo"])
        .write_stdin("foobar\n")
        .assert()
        .success()
        .stdout(predicate::str::is_match(r"^\d+\tfoobar").unwrap());
}

#[test]
fn extended_grammar_or_and_negate() {
    // 'foo (bar | qux) !no' — every match must contain 'foo' AND
    // (bar OR qux) AND must not contain 'no'.
    fuzzy_tui()
        .args(["--filter", "foo bar | qux !no"])
        .write_stdin(
            "foo and bar\n\
             foo plus qux\n\
             contains qux but no foo\n\
             foo and bar but no\n\
             nothing\n",
        )
        .assert()
        .success()
        .stdout(
            predicate::str::contains("foo and bar")
                .and(predicate::str::contains("foo plus qux"))
                .and(predicate::str::contains("contains qux but no foo").not())
                .and(predicate::str::contains("foo and bar but no").not())
                .and(predicate::str::contains("nothing").not()),
        );
}

#[test]
fn nth_field_selection() {
    // Column-3 contains "boston" only on rows 1 and 3.
    fuzzy_tui()
        .args(["--filter", "boston", "--delimiter", ",", "--nth", "3"])
        .write_stdin(
            "alice,42,boston\n\
             bob,30,seattle\n\
             carol,55,boston\n"
        )
        .assert()
        .success()
        .stdout(
            predicate::str::contains("alice,42,boston")
                .and(predicate::str::contains("carol,55,boston"))
                .and(predicate::str::contains("seattle").not()),
        );
}

#[test]
fn bash_emits_key_bindings_script() {
    fuzzy_tui()
        .arg("--bash")
        .assert()
        .success()
        .stdout(
            predicate::str::contains("### key-bindings.bash ###")
                .and(predicate::str::contains("fuzzy-tui")) // rebranded from fzf
                .and(predicate::str::contains(" fzf ").not()),
        );
}
