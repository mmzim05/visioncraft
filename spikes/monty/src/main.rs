//! Spike: run user scripts in the Monty Python sandbox.
#![forbid(unsafe_code)]

use std::time::{Duration, Instant};

use monty::MontyRun;
use monty_types::{CompileOptions, MontyObject, PrintWriter, ResourceLimits, ResourceTracker};

fn compile(code: &str, inputs: &[&str]) -> MontyRun {
    let names = inputs.iter().map(|name| (*name).to_owned()).collect();
    MontyRun::new(
        code.to_owned(),
        "script.py",
        names,
        CompileOptions::default(),
    )
    .expect("script compiles")
}

fn main() {
    // 1. Structured values in and out: pins and results are lists, dicts, numbers.
    let mut runner = compile(
        "hits = [p for p in points if p[0] > threshold]\n\
         {'count': len(hits), 'mean_y': sum(p[1] for p in hits) / len(hits)}",
        &["points", "threshold"],
    );
    let points = MontyObject::list((0..10).map(|i| {
        MontyObject::list([
            MontyObject::float(f64::from(i)),
            MontyObject::float(f64::from(i) * 2.0),
        ])
    }));
    let result = runner.run(
        vec![points, MontyObject::float(4.5)],
        ResourceTracker::default(),
        PrintWriter::Disabled,
    );
    println!("1 structured: {result:?}");

    // 2. Time limit.
    let limits = ResourceLimits {
        max_feed_duration: Some(Duration::from_millis(20)),
        ..ResourceLimits::default()
    };
    let mut spin = compile("while True: pass", &[]);
    let started = Instant::now();
    let result = spin.run(vec![], ResourceTracker::new(limits), PrintWriter::Disabled);
    println!(
        "2 time limit 20 ms: stopped after {:?}: {:?}",
        started.elapsed(),
        result.err().map(|e| e.to_string())
    );

    // 3. Recursion limit.
    let mut deep = compile("def f(n):\n    return f(n + 1)\nf(0)", &[]);
    let result = deep.run(vec![], ResourceTracker::default(), PrintWriter::Disabled);
    println!(
        "3 recursion: {:?}",
        result
            .err()
            .map(|e| e.to_string().lines().last().unwrap_or("").to_owned())
    );

    // 4. No ambient access.
    for code in [
        "open('/etc/passwd').read()",
        "import os\nos.listdir('/')",
        "import socket",
    ] {
        let mut escape = compile(code, &[]);
        let result = escape.run(vec![], ResourceTracker::default(), PrintWriter::Disabled);
        println!(
            "4 {:?}: {:?}",
            code.lines().next().unwrap_or(""),
            result.map_err(|e| e.to_string().lines().last().unwrap_or("").to_owned())
        );
    }

    // 5. Call overhead: compile once, run many times.
    let mut add = compile("a + b", &["a", "b"]);
    let runs = 100_000;
    let started = Instant::now();
    for i in 0..runs {
        let inputs = vec![MontyObject::int(i), MontyObject::int(1)];
        let _ = add.run(inputs, ResourceTracker::default(), PrintWriter::Disabled);
    }
    println!(
        "5 call overhead: {:?} per run",
        started.elapsed() / runs as u32
    );

    // 6. Raw speed: sum of squares over a million integers.
    let mut heavy = compile(
        "total = 0\nfor i in range(1000000):\n    total += i * i\ntotal",
        &[],
    );
    let started = Instant::now();
    let result = heavy.run(vec![], ResourceTracker::default(), PrintWriter::Disabled);
    println!("6 loop of 1e6: {:?} in {:?}", result, started.elapsed());

    // 7. What DESIGN.md needs from scripts: classes, string formatting, dicts, math.
    let mut features = compile(
        "import math\n\
         class Stats:\n    def __init__(self):\n        self.items = []\n    def add(self, v):\n        self.items.append(v)\n    def mean(self):\n        return sum(self.items) / len(self.items)\n\
         s = Stats()\n\
         for key, v in {'a': 1.5, 'b': 2.5}.items():\n    s.add(v)\n\
         f'{s.mean():.2f} {math.sqrt(16)} {sorted([3, 1, 2])}'",
        &[],
    );
    let result = features.run(vec![], ResourceTracker::default(), PrintWriter::Disabled);
    println!("7 features: {result:?}");
}
