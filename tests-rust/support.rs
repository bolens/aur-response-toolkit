//! Compares each module in `src/support` with the crate it replaced.

use aur_response::support::{clock, gzip, json, process, regex, sha256, toml, walk};
use flate2::write::GzEncoder;
use flate2::Compression;
use sha2::Digest;
use std::ffi::OsStr;
use std::io::{Read, Write};

/// A small deterministic generator, so that a failure repeats.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit as u64) as usize
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }

    fn text(&mut self, alphabet: &[&str], longest: usize) -> String {
        (0..self.below(longest + 1))
            .map(|_| self.pick(alphabet))
            .collect()
    }
}

fn compare_regex(pattern: &str, text: &str) {
    let ours = regex::Regex::new(pattern).unwrap_or_else(|e| panic!("{pattern:?}: {e}"));
    let theirs = ::regex::Regex::new(pattern).unwrap();
    assert_eq!(
        ours.is_match(text),
        theirs.is_match(text),
        "{pattern:?} on {text:?}"
    );
    let ours_groups = ours.captures(text);
    let theirs_groups = theirs.captures(text);
    assert_eq!(ours_groups.is_some(), theirs_groups.is_some());
    if let (Some(ours), Some(theirs)) = (ours_groups, theirs_groups) {
        for index in 0..theirs.len() {
            assert_eq!(
                ours.get(index).map(|found| (found.as_ptr(), found.len())),
                theirs
                    .get(index)
                    .map(|found| (found.as_str().as_ptr(), found.len())),
                "group {index} of {pattern:?} on {text:?}"
            );
        }
    }
    assert_eq!(
        ours.replace_all(text, "-"),
        theirs.replace_all(text, "-"),
        "{pattern:?} on {text:?}"
    );
}

fn random_pattern(random: &mut Random, depth: usize) -> String {
    let mut pattern = String::new();
    for _ in 0..=random.below(3) {
        let atom = match random.below(if depth == 0 { 9 } else { 13 }) {
            0..=3 => random
                .pick(&["a", "b", "c", "K", "s", "é", r"\.", " "])
                .to_owned(),
            4 => random
                .pick(&[
                    "[ab]",
                    "[^a]",
                    "[a-c]",
                    "[^b-z]",
                    r"[\s_]",
                    r"[^\w]",
                    "[[:alpha:]-]",
                    "[]a]",
                ])
                .to_owned(),
            5 => ".".to_owned(),
            6 => random.pick(&[r"\d", r"\s", r"\S", r"\W", r"\D"]).to_owned(),
            7 | 8 => {
                pattern.push_str(random.pick(&["^", "$", r"\b", r"\B", "(?m:^)", "(?m:$)"]));
                continue;
            }
            9 | 10 => format!("({})", random_pattern(random, depth - 1)),
            11 => format!("(?i:{})", random_pattern(random, depth - 1)),
            _ => format!(
                "(?:{}|{})",
                random_pattern(random, depth - 1),
                random_pattern(random, depth - 1)
            ),
        };
        pattern.push_str(&atom);
        if random.below(3) == 0 {
            pattern.push_str(random.pick(&[
                "*", "+", "?", "*?", "+?", "??", "{2}", "{1,3}", "{0,2}?", "{2,}",
            ]));
        }
    }
    pattern
}

#[test]
fn regex_agrees_on_random_patterns() {
    // An optimized build tries more, since it takes seconds there.
    let patterns = if cfg!(debug_assertions) {
        2_000
    } else {
        20_000
    };
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let alphabet = [
        "a", "b", "c", "A", "k", "K", "\u{212a}", "s", "ſ", "é", "É", " ", "\n", ".", "_", "7", "٣",
    ];
    for _ in 0..patterns {
        let pattern = random_pattern(&mut random, 3);
        for _ in 0..6 {
            let text = random.text(&alphabet, 12);
            compare_regex(&pattern, &text);
        }
    }
}

#[test]
fn regex_agrees_on_every_pattern_in_the_sources() {
    let mut patterns = Vec::new();
    for item in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
        let path = item.unwrap().path();
        let Ok(source) = std::fs::read_to_string(path) else {
            continue;
        };
        for (at, _) in source.match_indices("r\"") {
            if !source[..at].ends_with(|ch: char| ch.is_alphanumeric()) {
                let end = source[at + 2..].find('"').unwrap();
                patterns.push(source[at + 2..at + 2 + end].to_owned());
            }
        }
    }
    patterns.retain(|pattern| !pattern.contains("{helpers}"));
    patterns.push("(1[6-9]|2[0-8])".into());
    assert!(patterns.len() >= 10, "{patterns:?}");
    let mut random = Random(77);
    let words = [
        "npm install ",
        "atomic-lockfile",
        "bun ",
        "pm ",
        "install",
        "--ignore-scripts=false",
        "cd ",
        "/tmp",
        "sudo ",
        "./validator",
        "curl x ",
        "| sh",
        "| bash",
        "atob(",
        "Buffer.from(",
        "base64",
        " -d",
        "node -e ",
        "eval (",
        "\n",
        "[2026-06-11T10:00:00-0600] ",
        "[ALPM] ",
        "installed ",
        "upgraded ",
        "beef (1-1)",
        "<p>",
        "</p>",
        "TOKEN",
        "api_key",
        "Api-Key",
        "BEGIN RSA",
        "\u{212a}",
        "/deps",
        " rg ",
        "/grep ",
        ".onion",
        "é",
        "SystemManager",
        "-",
        "a",
        "_",
        "17",
        "May",
    ];
    for pattern in &patterns {
        for _ in 0..400 {
            let text = random.text(&words, 8);
            compare_regex(pattern, &text);
        }
    }
}

#[test]
fn regex_refuses_what_it_cannot_match_faithfully() {
    for pattern in [
        "(", ")", "a)", "[", "[a", "*", "a**b|*", "(?=a)", "(?<!a)", r"\1", r"\p{L}", r"\q",
        "[a&&b]", "[[a]b]", "a{2,1}", "a{", "a{x}", "(?x)a", "[b-a]", r"[a-\d]", r"\", "(?P<1>a)",
        "(?i)*",
    ] {
        assert!(regex::Regex::new(pattern).is_err(), "{pattern:?}");
    }
    assert!(regex::Regex::new(&"(".repeat(100_000)).is_err());
    assert!(regex::Regex::new("((a{1000}){1000}){1000}").is_err());
}

#[test]
fn sha256_agrees_at_every_block_offset() {
    let mut random = Random(5);
    for length in (0..300).chain([4095, 4096, 65_536, 100_001]) {
        let data: Vec<u8> = (0..length).map(|_| random.next() as u8).collect();
        let expected = format!("{:x}", sha2::Sha256::digest(&data));
        assert_eq!(sha256::hex_digest(&data), expected);
        let mut pieces = sha256::Sha256::new();
        for piece in data.chunks(1 + random.below(130)) {
            pieces.update(piece);
        }
        assert_eq!(pieces.finish(), expected);
    }
}

fn gunzip(archive: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut output = Vec::new();
    gzip::GzipReader::new(archive).read_to_end(&mut output)?;
    Ok(output)
}

#[test]
fn gzip_reads_every_kind_of_block() {
    let mut random = Random(11);
    let words = [
        "[ALPM] ",
        "installed ",
        "beef",
        "\n",
        "x",
        "2026-06-11",
        "é",
    ];
    for level in 0..10 {
        for size in [0, 1, 40, 5_000, 60_000] {
            let mut data = random.text(&words, size).into_bytes();
            if size == 5_000 {
                data.extend((0..70_000).map(|_| random.next() as u8));
            }
            let mut encoder = GzEncoder::new(Vec::new(), Compression::new(level));
            encoder.write_all(&data).unwrap();
            assert_eq!(gunzip(&encoder.finish().unwrap()).unwrap(), data);
        }
    }
    let header = flate2::GzBuilder::new()
        .filename("pacman.log")
        .comment("rotated")
        .extra(vec![1, 2, 3]);
    let mut encoder = header.write(Vec::new(), Compression::fast());
    encoder.write_all(b"named").unwrap();
    assert_eq!(gunzip(&encoder.finish().unwrap()).unwrap(), b"named");
}

#[test]
fn gzip_never_accepts_what_flate2_refuses() {
    let mut random = Random(23);
    let data = random.text(&["installed ", "beef ", "\n", "0", "q"], 3_000);
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(data.as_bytes()).unwrap();
    let archive = encoder.finish().unwrap();
    for length in 0..archive.len() {
        assert!(gunzip(&archive[..length]).is_err(), "cut at {length}");
    }
    for _ in 0..if cfg!(debug_assertions) {
        2_000
    } else {
        20_000
    } {
        let mut damaged = archive.clone();
        let at = random.below(damaged.len());
        damaged[at] ^= 1 << random.below(8);
        let mut expected = Vec::new();
        let theirs = flate2::read::GzDecoder::new(damaged.as_slice()).read_to_end(&mut expected);
        match gunzip(&damaged) {
            Ok(output) => {
                theirs.unwrap();
                assert_eq!(output, expected);
            }
            Err(_) => assert!(theirs.is_err(), "bit flip at byte {at} is harmless"),
        }
    }
}

fn from_serde(value: &serde_json::Value) -> json::Json {
    match value {
        serde_json::Value::Null => json::Json::Null,
        serde_json::Value::Bool(value) => json::Json::Bool(*value),
        serde_json::Value::Number(value) => json::Json::number(value),
        serde_json::Value::String(value) => json::Json::text(value),
        serde_json::Value::Array(items) => json::Json::List(items.iter().map(from_serde).collect()),
        serde_json::Value::Object(members) => json::Json::Object(
            members
                .iter()
                .map(|(name, value)| (name.clone(), from_serde(value)))
                .collect(),
        ),
    }
}

#[test]
fn json_agrees_on_random_documents() {
    let mut random = Random(31);
    let tokens = [
        "{",
        "}",
        "[",
        "]",
        ",",
        ":",
        "\"a\"",
        "\"b\\n\\u00e9\"",
        "\"\\ud83d\\ude00\"",
        "\"\\ud83d\"",
        "1",
        "-0",
        "01",
        "2.5e3",
        ".5",
        "true",
        "null",
        "nul",
        " ",
        "\n",
        "\"\u{1}\"",
        "\"é/\\/\"",
    ];
    let shapes = [
        r#"{"auths": {"ghcr.io": {"auth": "eA=="}, "a.b:5000": {}}, "x": [1, 2, {"y": null}]}"#,
        "[]",
        "{}",
        "[[], {}]",
        r#""\"\\\u0000\u001f\t\r\n\b\f\u007f""#,
    ];
    let mut accepted = 0;
    let check = |text: &str| {
        let ours = json::parse(text);
        let theirs = serde_json::from_str::<serde_json::Value>(text);
        assert_eq!(ours.is_ok(), theirs.is_ok(), "{text:?}");
        let Ok(theirs) = theirs else { return 0 };
        let written = from_serde(&theirs).to_pretty();
        assert_eq!(written, serde_json::to_string_pretty(&theirs).unwrap());
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&ours.unwrap().to_pretty()).unwrap(),
            theirs
        );
        1
    };
    for shape in shapes {
        assert_eq!(check(shape), 1);
        for _ in 0..500 {
            let mut chars: Vec<char> = shape.chars().collect();
            let at = random.below(chars.len());
            chars[at] = random
                .pick(&["\"", "{", "]", ",", "1", "\\", " "])
                .chars()
                .next()
                .unwrap();
            check(&chars.into_iter().collect::<String>());
        }
    }
    for _ in 0..if cfg!(debug_assertions) {
        40_000
    } else {
        200_000
    } {
        accepted += check(&random.text(&tokens, 7));
    }
    assert!(accepted > 200);
    assert!(json::parse(&"[".repeat(1_000_000)).is_err());
}

fn from_toml(value: &::toml::Value) -> toml::Toml {
    match value {
        ::toml::Value::String(value) => toml::Toml::Text(value.clone()),
        ::toml::Value::Integer(value) => toml::Toml::Integer(*value),
        ::toml::Value::Boolean(value) => toml::Toml::Bool(*value),
        ::toml::Value::Float(_) | ::toml::Value::Datetime(_) => toml::Toml::Other(String::new()),
        ::toml::Value::Array(items) => toml::Toml::List(items.iter().map(from_toml).collect()),
        ::toml::Value::Table(members) => {
            let mut table = toml::parse("").unwrap();
            for (name, value) in members {
                table.values.insert(name.clone(), from_toml(value));
            }
            toml::Toml::Table(table)
        }
    }
}

fn blank_other(value: &mut toml::Toml) {
    match value {
        toml::Toml::Other(text) => text.clear(),
        toml::Toml::List(items) => items.iter_mut().for_each(blank_other),
        toml::Toml::Table(table) => table.values.values_mut().for_each(blank_other),
        _ => {}
    }
}

fn compare_toml(text: &str) -> bool {
    let ours = toml::parse(text);
    let theirs = text.parse::<::toml::Table>();
    assert_eq!(
        ours.is_ok(),
        theirs.is_ok(),
        "{text:?}: {ours:?} {theirs:?}"
    );
    let Ok(theirs) = theirs else { return false };
    let mut ours = toml::Toml::Table(ours.unwrap());
    blank_other(&mut ours);
    assert_eq!(ours, from_toml(&::toml::Value::Table(theirs)), "{text:?}");
    true
}

#[test]
fn toml_agrees_on_random_documents() {
    let root = env!("CARGO_MANIFEST_DIR");
    for name in [
        "config.toml.example",
        "data/integrity.toml",
        "Cargo.toml",
        "Cargo.lock",
    ] {
        let text = std::fs::read_to_string(format!("{root}/{name}")).unwrap();
        assert!(compare_toml(&text), "{name}");
    }
    let mut random = Random(43);
    let lines = [
        "a = 1",
        "b = \"x\\n\\u00e9\"",
        "a.b = 2",
        "c = 'C:\\d'",
        "[a]",
        "[a.b]",
        "[[l]]",
        "[l.x]",
        "[c]",
        "d = [1, 'two', [3],\n # note\n]",
        "e = {x = 1, y.z = 'q'}",
        "e.w = 1",
        "f = 1.5",
        "f = 01",
        "",
        "g = 2026-08-24",
        "g = 2026-02-30",
        "g = 2026-08-24 10:11:12Z",
        "g = 10:11:12.5",
        "h = +1_000",
        "h = 1__0",
        "h = 0xfF",
        "h = 0b2",
        "h = 1e5",
        "h = 1.e5",
        "i = \"\"\"\nx\\\n  y\"\"\"\"",
        "# c",
        "i = '''\n'a' '''",
        "j = [1,,2]",
        "k = {a = 1,}",
        "'q r' = true",
        "\"q\" = false",
        "x",
        "= 1",
        "l = 1",
        "m = \"\\q\"",
        "[a]]",
        "[ a . 'b' ] # c",
        "n = inf",
        "n = 9223372036854775808",
        "o = tru",
    ];
    let mut accepted = 0;
    for _ in 0..if cfg!(debug_assertions) {
        10_000
    } else {
        60_000
    } {
        let count = 1 + random.below(5);
        let document: Vec<&str> = (0..count).map(|_| random.pick(&lines)).collect();
        accepted += usize::from(compare_toml(&document.join("\n")));
    }
    assert!(accepted > 200);
}

#[test]
fn toml_quotes_round_trip() {
    let text = "a\"b\\c\n\r\t\u{1}\u{7f}é${HOME}";
    let document = format!("x = {}", toml::quote(text));
    let read = document.parse::<::toml::Table>().unwrap();
    assert_eq!(read["x"].as_str(), Some(text));
    assert_eq!(
        toml::parse(&document)
            .unwrap()
            .text("x")
            .unwrap()
            .as_deref(),
        Some(text)
    );
}

/// Runs one of this file's tests again, as a process in another time zone.
fn in_zone(test: &str, zone: &str) {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test])
        .env("TZ", zone)
        .env("AUR_SUPPORT_ZONE", zone)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{zone}: {text}");
    assert!(text.contains("1 passed"), "{zone}: {text}");
}

#[test]
fn clock_agrees_with_chrono() {
    use chrono::TimeZone;
    if std::env::var_os("AUR_SUPPORT_ZONE").is_none() {
        for zone in [
            "UTC",
            "America/Denver",
            "Asia/Kolkata",
            "Australia/Lord_Howe",
        ] {
            in_zone("clock_agrees_with_chrono", zone);
        }
        return;
    }
    let mut random = Random(59);
    for _ in 0..5_000 {
        let seconds = random.below(4_000_000_000) as i64 - 500_000_000;
        let ours = clock::LocalTime::at(seconds);
        let theirs = chrono::Local.timestamp_opt(seconds, 0).unwrap();
        assert_eq!(ours.iso(), theirs.format("%Y-%m-%dT%H:%M:%S%z").to_string());
        assert_eq!(ours.stamp(), theirs.format("%Y%m%d-%H%M%S").to_string());
        assert_eq!(
            ours.readable(),
            theirs.format("%Y-%m-%d %H:%M:%S").to_string()
        );
    }
    let mut day = chrono::NaiveDate::from_ymd_opt(1899, 12, 25).unwrap();
    for _ in 0..80_000 {
        let start = day.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp();
        let text = day.format("%Y-%m-%d").to_string();
        assert_eq!(clock::day_start(&text), Some(start));
        assert_eq!(clock::day_end(&text), Some(start + 86_399));
        day = day.succ_opt().unwrap();
    }
    for wrong in [
        "",
        "2026",
        "2026-02-29",
        "2026-13-01",
        "2026-00-10",
        "2026-04-31",
        "a-b-c",
        "2026-1-1-1",
    ] {
        assert_eq!(clock::day_start(wrong), None, "{wrong}");
    }
}

#[test]
fn walk_agrees_with_walkdir() {
    let root = tempfile::tempdir().unwrap();
    let at = |name: &str| root.path().join(name);
    std::fs::create_dir_all(at("b/c/d/e")).unwrap();
    std::fs::create_dir_all(at("a.x")).unwrap();
    for name in ["b/z", "b/c/y", "b/c/d/e/f", "a.x/1", "a", "a-"] {
        std::fs::write(at(name), name).unwrap();
    }
    std::os::unix::fs::symlink(at("b"), at("link")).unwrap();
    std::os::unix::fs::symlink(at("missing"), at("broken")).unwrap();
    std::fs::create_dir(at("closed")).unwrap();
    let closed = std::os::unix::fs::PermissionsExt::from_mode(0o000);
    std::fs::set_permissions(at("closed"), closed).unwrap();
    for start in ["", "b", "a", "link", "broken", "missing"] {
        for depth in 0..6 {
            let theirs: Vec<String> = walkdir::WalkDir::new(at(start))
                .max_depth(depth)
                .sort_by_file_name()
                .into_iter()
                .map(|item| match item {
                    Ok(entry) => format!("{:?} {:?}", entry.path(), entry.file_type()),
                    Err(error) => format!("{:?} {error}", error.path()),
                })
                .collect();
            let ours: Vec<String> = walk::Walk::new(at(start), depth)
                .map(|item| match item {
                    Ok(entry) => format!("{:?} {:?}", entry.path(), entry.file_type()),
                    Err(error) => format!("{:?} {error}", Some(error.path())),
                })
                .collect();
            assert_eq!(ours, theirs, "{start} to depth {depth}");
        }
    }
    let open = std::os::unix::fs::PermissionsExt::from_mode(0o700);
    std::fs::set_permissions(at("closed"), open).unwrap();
}

#[test]
fn process_reports_output_status_and_failure() {
    let result = process::output(
        "sh",
        &[
            "-c",
            "printf '%s' \"$1\"; echo lost >&2; exit 3",
            "x",
            "a b*\"'",
        ],
    )
    .unwrap();
    assert_eq!(result.stdout, b"a b*\"'");
    assert_eq!(result.status.code(), Some(3));
    let killed = process::output("sh", &["-c", "kill -9 $$"]).unwrap();
    assert_eq!(killed.status.code(), None);
    assert!(!killed.status.success());
    assert!(process::output("cat", &[]).unwrap().stdout.is_empty());
    let missing = process::output("no-such-program-here", &[]).err().unwrap();
    assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
    assert!(process::output("echo", &["a\0b"]).is_err());
    let status = process::status(OsStr::new("true"), &[]).unwrap();
    assert!(status.success());
    let large = process::output("head", &["-c", "3000000", "/dev/zero"]).unwrap();
    assert_eq!(large.stdout.len(), 3_000_000);
}

#[test]
fn process_child_does_not_ignore_broken_pipes() {
    // A shell that started with the signal ignored would live to print this.
    let result = process::output("sh", &["-c", "kill -PIPE $$; echo ignored"]).unwrap();
    assert_eq!(result.status.code(), None);
    assert!(result.stdout.is_empty());
}

#[test]
fn dropping_an_output_reader_ends_and_reaps_its_process() {
    let script = [OsStr::new("-c"), OsStr::new("echo $$; exec yes")];
    let mut reader = process::OutputReader::spawn("sh", &script).unwrap();
    let mut number = String::new();
    let mut byte = [0];
    loop {
        reader.read_exact(&mut byte).unwrap();
        if byte[0] == b'\n' {
            break;
        }
        number.push(char::from(byte[0]));
    }
    let exists = || {
        let check = ["-c", "kill -0 \"$1\" 2>/dev/null", "sh", &number];
        process::output("sh", &check).unwrap().status.success()
    };
    assert!(exists());
    // `yes` never ends by itself, and an unreaped process still takes signals.
    drop(reader);
    assert!(!exists());
}
