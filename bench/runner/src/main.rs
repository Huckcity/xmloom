#![allow(
    clippy::should_implement_trait,
    clippy::type_complexity,
    clippy::large_enum_variant,
    clippy::mutable_key_type,
    clippy::if_same_then_else,
    clippy::too_many_arguments,
    clippy::field_reassign_with_default,
    clippy::never_loop,
    clippy::match_like_matches_macro,
    clippy::collapsible_if,
    clippy::collapsible_else_if,
    clippy::new_without_default,
    clippy::only_used_in_recursion,
    clippy::manual_strip,
    clippy::redundant_guards,
    clippy::while_let_loop,
    clippy::needless_range_loop
)]
mod common;
mod qt3;
mod xslt30;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn json_escape(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).cloned().unwrap_or_default();
    match mode.as_str() {
        "qt3-set" => {
            // worker: run one test-set file, print JSONL
            let suite = PathBuf::from(arg(&args, "--suite").unwrap());
            let set = PathBuf::from(arg(&args, "--set").unwrap());
            let only = arg(&args, "--test");
            let with_results = args.iter().any(|a| a == "--results");
            let child = std::thread::Builder::new().stack_size(512 * 1024 * 1024).spawn(move || {
                let (_, envs) = qt3::load_catalog(&suite);
                let stdout = std::io::stdout();
                let mut emit = |set: &str, r: qt3::TestResult| {
                    let mut l = stdout.lock();
                    let res = if with_results { format!(",\"result\":\"{}\"", json_escape(r.result_xml.as_deref().unwrap_or(""))) } else { String::new() };
                    writeln!(l, "{{\"set\":\"{}\",\"name\":\"{}\",\"status\":\"{}\",\"detail\":\"{}\"{}}}", json_escape(set), json_escape(&r.name), r.status, json_escape(&r.detail), res).ok();
                    l.flush().ok();
                };
                qt3::run_set(&suite, &set, &envs, only.as_deref(), &mut emit);
            }).unwrap();
            child.join().ok();
        }
        "xslt30-set" => {
            let set = PathBuf::from(arg(&args, "--set").unwrap());
            let only = arg(&args, "--test");
            let child = std::thread::Builder::new().stack_size(512 * 1024 * 1024).spawn(move || {
                let stdout = std::io::stdout();
                let mut emit = |set: &str, r: qt3::TestResult| {
                    let mut l = stdout.lock();
                    writeln!(l, "{{\"set\":\"{}\",\"name\":\"{}\",\"status\":\"{}\",\"detail\":\"{}\"}}", json_escape(set), json_escape(&r.name), r.status, json_escape(&r.detail)).ok();
                    l.flush().ok();
                };
                xslt30::run_set(&set, only.as_deref(), &mut emit);
            }).unwrap();
            child.join().ok();
        }
        "qt3" | "xslt30" => {
            let is_x = mode == "xslt30";
            let suite = PathBuf::from(arg(&args, "--suite").unwrap_or(if is_x {
                "bench/corpus/xslt30".into()
            } else {
                "bench/corpus/qt3".into()
            }));
            let out = PathBuf::from(arg(&args, "--out").unwrap_or(if is_x {
                "bench/results/xslt30.jsonl".into()
            } else {
                "bench/results/qt3.jsonl".into()
            }));
            let filter = arg(&args, "--filter");
            let jobs: usize = arg(&args, "--jobs")
                .and_then(|j| j.parse().ok())
                .unwrap_or(12);
            let timeout: u64 = arg(&args, "--timeout")
                .and_then(|j| j.parse().ok())
                .unwrap_or(120);
            let with_results = args.iter().any(|a| a == "--results");
            let sets = if is_x {
                xslt30::load_catalog(&suite)
            } else {
                qt3::load_catalog(&suite).0
            };
            let sets: Vec<PathBuf> = sets
                .into_iter()
                .filter(|s| {
                    filter
                        .as_ref()
                        .map(|f| s.to_string_lossy().contains(f.as_str()))
                        .unwrap_or(true)
                })
                .collect();
            std::fs::create_dir_all(out.parent().unwrap()).ok();
            let exe = std::env::current_exe().unwrap();
            let start = Instant::now();
            let results = std::sync::Mutex::new(Vec::<String>::new());
            let queue = std::sync::Mutex::new(sets.clone());
            std::thread::scope(|s| {
                for _ in 0..jobs {
                    s.spawn(|| loop {
                        let set = match queue.lock().unwrap().pop() {
                            Some(x) => x,
                            None => break,
                        };
                        let mut cmd = Command::new(&exe);
                        cmd.args([if is_x { "xslt30-set" } else { "qt3-set" }, "--suite", suite.to_str().unwrap(), "--set", set.to_str().unwrap()]);
                        if with_results {
                            cmd.arg("--results");
                        }
                        let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
                        let stdout = child.stdout.take().unwrap();
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                                if tx.send(line).is_err() {
                                    break;
                                }
                            }
                        });
                        let deadline = Instant::now() + Duration::from_secs(timeout);
                        let mut lines = vec![];
                        let mut timed_out = false;
                        loop {
                            match rx.recv_timeout(Duration::from_millis(200)) {
                                Ok(l) => lines.push(l),
                                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                                Err(_) => {
                                    if Instant::now() > deadline {
                                        child.kill().ok();
                                        timed_out = true;
                                        break;
                                    }
                                }
                            }
                        }
                        let status = child.wait();
                        if timed_out || !status.map(|s| s.success()).unwrap_or(false) {
                            lines.push(format!("{{\"set\":\"{}\",\"name\":\"#crash-or-timeout\",\"status\":\"fail\",\"detail\":\"{}\"}}", json_escape(&set.to_string_lossy()), if timed_out { "timeout" } else { "crash" }));
                        }
                        results.lock().unwrap().extend(lines);
                    });
                }
            });
            let lines = results.into_inner().unwrap();
            std::fs::write(&out, lines.join("\n") + "\n").unwrap();
            // summary
            let mut by: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
            for l in &lines {
                let st = l
                    .split("\"status\":\"")
                    .nth(1)
                    .and_then(|x| x.split('"').next())
                    .unwrap_or("?")
                    .to_string();
                let set = l
                    .split("\"set\":\"")
                    .nth(1)
                    .and_then(|x| x.split('"').next())
                    .unwrap_or("?")
                    .to_string();
                let grp = if is_x {
                    set.clone()
                } else {
                    set.split('-').next().unwrap_or("?").to_string()
                };
                *by.entry(grp).or_default().entry(st.clone()).or_default() += 1;
                *by.entry("TOTAL".into()).or_default().entry(st).or_default() += 1;
            }
            println!("| group | pass | fail | wrong-error | error | n/a | pass % |");
            println!("|---|---|---|---|---|---|---|");
            for (g, m) in &by {
                let p = *m.get("pass").unwrap_or(&0);
                let f = *m.get("fail").unwrap_or(&0);
                let w = *m.get("wrong-error").unwrap_or(&0);
                let e = *m.get("error").unwrap_or(&0);
                let n = *m.get("n/a").unwrap_or(&0);
                let tot = p + f + w + e;
                println!(
                    "| {} | {} | {} | {} | {} | {} | {:.1} |",
                    g,
                    p,
                    f,
                    w,
                    e,
                    n,
                    if tot > 0 {
                        100.0 * p as f64 / tot as f64
                    } else {
                        0.0
                    }
                );
            }
            println!("elapsed {:.1}s", start.elapsed().as_secs_f64());
        }
        "profile" => {
            // runner profile RULES FILES...
            let rules = args[2].clone();
            let files: Vec<String> = args[3..].to_vec();
            let guard = pprof::ProfilerGuardBuilder::default()
                .frequency(997)
                .blocklist(&["libc", "libgcc", "pthread", "vdso"])
                .build()
                .unwrap();
            let ss = if rules.ends_with(".sch") {
                xmloom::schematron::compile_schematron_file(
                    std::path::Path::new(&rules),
                    &Default::default(),
                )
                .unwrap()
                .stylesheet
            } else {
                xmloom::xslt::compile_stylesheet_file(std::path::Path::new(&rules)).unwrap()
            };
            let t = Instant::now();
            for _ in 0..3 {
                for f in &files {
                    let d = qt3::load_file(std::path::Path::new(f), None).unwrap();
                    xmloom::schematron::validate_with(&ss, &d).unwrap();
                }
            }
            eprintln!("validated in {:?}", t.elapsed());
            if let Ok(report) = guard.report().build() {
                let file = std::fs::File::create("/tmp/flame.svg").unwrap();
                report.flamegraph(file).unwrap();
                // text summary: self time per function
                let mut selfc: std::collections::HashMap<String, usize> =
                    std::collections::HashMap::new();
                let mut incl: std::collections::HashMap<String, usize> =
                    std::collections::HashMap::new();
                let mut total = 0;
                for (frames, count) in report.data.iter() {
                    let count = *count as usize;
                    total += count;
                    let names: Vec<String> = frames
                        .frames
                        .iter()
                        .map(|f| f.first().map(|s| s.name()).unwrap_or_default())
                        .collect();
                    if let Some(first) = names.first() {
                        *selfc.entry(first.clone()).or_default() += count;
                    }
                    let mut seen = std::collections::HashSet::new();
                    for n in &names {
                        if seen.insert(n.clone()) {
                            *incl.entry(n.clone()).or_default() += count;
                        }
                    }
                }
                let mut v: Vec<_> = selfc.into_iter().collect();
                v.sort_by_key(|x| std::cmp::Reverse(x.1));
                println!("== self (total {})", total);
                for (n, c) in v.iter().take(35) {
                    println!("{:6.2}% {}", 100.0 * *c as f64 / total as f64, n);
                }
                let mut v: Vec<_> = incl.into_iter().collect();
                v.sort_by_key(|x| std::cmp::Reverse(x.1));
                println!("== inclusive");
                for (n, c) in v.iter().take(60) {
                    println!("{:6.2}% {}", 100.0 * *c as f64 / total as f64, n);
                }
            }
        }
        _ => eprintln!("usage: runner qt3|qt3-set ..."),
    }
}
