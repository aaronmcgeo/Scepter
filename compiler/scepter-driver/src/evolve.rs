//! `scepter tune --evolve matmul`: looks for a faster form of a kernel, for this computer (docs/tuning.md).
//!
//! A variant is a list of genes: how many rows and vectors the innermost loop computes, how often it is unrolled, and the
//! sizes of the blocks. The search keeps the fastest variants, mixes and changes them, and measures the new ones until the
//! time is over. Every variant is a program of its own (evolve.scep) that first compares its products with a plain loop, and
//! whose numbers have to be those of the normal kernel to the last digit: nothing that is only fast can win. The winner then
//! runs against the normal kernel, taking turns. If it is at least 3% faster, every later build on this computer uses it.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use crate::cache;

/// Name, values, and whether another value needs another compilation.
struct Gene {
    name: &'static str,
    values: &'static [i64],
    compiled: bool,
}

const MATMUL: &[Gene] = &[
    Gene {
        name: "MR",
        values: &[3, 4, 5, 6, 7, 8, 10, 12, 14],
        compiled: true,
    },
    Gene {
        name: "WIDE",
        values: &[1, 2, 3],
        compiled: true,
    },
    Gene {
        name: "STEPS",
        values: &[1, 2, 4],
        compiled: true,
    },
    Gene {
        name: "depth",
        values: &[128, 192, 256, 320, 384, 448, 512, 640],
        compiled: false,
    },
    Gene {
        name: "rows",
        values: &[1, 2, 3, 4, 6, 8, 12, 16],
        compiled: false,
    },
    Gene {
        name: "columns",
        values: &[32, 64, 96, 128, 192, 256, 384],
        compiled: false,
    },
];
/// The normal kernel: nothing is said about it.
type Variant = Option<Vec<i64>>;

const PROGRAM: &str = include_str!("evolve.scep");
/// So much faster than the normal kernel a winner has to be.
const LEAST: f64 = 1.03;

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn text(v: &Variant) -> String {
    v.as_ref().map_or("the normal kernel".to_string(), |v| {
        let parts: Vec<String> = MATMUL
            .iter()
            .zip(v)
            .map(|(g, x)| format!("{}={x}", g.name))
            .collect();
        parts.join(" ")
    })
}

/// Flags for the C compiler. `all`: with the sizes of the blocks, which are given to the program otherwise.
fn flags(v: &Variant, all: bool) -> String {
    let Some(v) = v else { return String::new() };
    let genes = MATMUL.iter().zip(v).filter(|(g, _)| g.compiled || all);
    let parts: Vec<String> = genes
        .map(|(g, x)| match g.compiled {
            true => format!("-DSCT_{}={x}", g.name),
            false => format!("-DSCT_SET_{}={x}", g.name.to_uppercase()),
        })
        .collect();
    parts.join(" ")
}

fn settings(v: &Variant) -> String {
    let Some(v) = v else { return String::new() };
    let genes = MATMUL.iter().zip(v).filter(|(g, _)| !g.compiled);
    let parts: Vec<String> = genes.map(|(g, x)| format!("{}={x}", g.name)).collect();
    parts.join(",")
}

/// Where the winner is kept.
fn winner_file() -> PathBuf {
    cache::root().join("evolved-kernels.txt")
}

/// Is this a flag that `flags` writes? Nothing else from the file reaches the C compiler.
fn is_known(flag: &str) -> bool {
    MATMUL.iter().any(|g| {
        let name = if g.compiled {
            g.name.to_string()
        } else {
            format!("SET_{}", g.name.to_uppercase())
        };
        flag.strip_prefix("-DSCT_")
            .and_then(|f| f.strip_prefix(name.as_str()))
            .and_then(|f| f.strip_prefix('='))
            .and_then(|v| v.parse::<i64>().ok())
            .is_some_and(|v| g.values.contains(&v))
    })
}

/// The flags for the kernels that were found on this computer, for a build that is for this computer.
pub fn found(version: &str) -> Vec<String> {
    if let Ok(own) = std::env::var("SCEPTER_KERNEL_FLAGS") {
        return own
            .split_whitespace()
            .filter(|f| is_known(f))
            .map(String::from)
            .collect();
    }
    if std::env::var("SCEPTER_TUNE").is_ok_and(|v| v == "off") {
        return Vec::new();
    }
    let Ok(text) = fs::read_to_string(winner_file()) else {
        return Vec::new();
    };
    let mut lines = text.lines();
    if lines.next() != Some(&format!("scepter {version}")) {
        return Vec::new(); // found with other kernels
    }
    let flags: Vec<String> = lines
        .next()
        .unwrap_or("")
        .split_whitespace()
        .map(String::from)
        .collect();
    if flags.len() == MATMUL.len() && flags.iter().all(|f| is_known(f)) {
        flags
    } else {
        Vec::new()
    }
}

struct Search {
    folder: PathBuf,
    /// The programs that are built already, by their flags.
    programs: HashMap<String, Option<PathBuf>>,
    /// The numbers of the normal kernel.
    numbers: String,
    wrong: usize,
}

impl Search {
    fn program(&mut self, v: &Variant) -> Option<PathBuf> {
        let flags = flags(v, false);
        if let Some(p) = self.programs.get(&flags) {
            return p.clone();
        }
        let source = self.folder.join("evolve.scep");
        let exe = self.folder.join(format!(
            "{}{}",
            self.programs.len(),
            crate::build::exe_suffix()
        ));
        let done = std::env::current_exe().and_then(|me| {
            Command::new(me)
                .args(["build", "--release"])
                .arg(&source)
                .arg("-o")
                .arg(&exe)
                .env(
                    "SCEPTER_KERNEL_FLAGS",
                    if flags.is_empty() { "none" } else { &flags },
                )
                .output()
        });
        let ok = done.is_ok_and(|o| o.status.success());
        let program = ok.then_some(exe);
        self.programs.insert(flags, program.clone());
        program
    }

    /// The speed in GFLOP/s, or None if the variant is wrong or cannot be built.
    fn measure(&mut self, v: &Variant) -> Option<f64> {
        let exe = self.program(v)?;
        let out = Command::new(exe)
            .env("SCEPTER_TUNE", "off")
            .env("SCEPTER_SETTINGS", settings(v))
            .output()
            .ok()?;
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        let mut lines: Vec<&str> = said.lines().collect();
        let speed = lines.pop()?.parse().ok()?;
        let verdict = lines.pop()?;
        let numbers = lines.join("\n");
        if v.is_none() && self.numbers.is_empty() {
            self.numbers.clone_from(&numbers);
        }
        if !out.status.success() || verdict != "right" || numbers != self.numbers {
            self.wrong += 1;
            return None;
        }
        Some(speed)
    }
}

/// A new variant from two good ones: each gene from one of them, and then usually one gene a step up or down.
fn child(good: &[(f64, Vec<i64>)], random: &mut Random) -> Vec<i64> {
    let a = &good[random.below(good.len())].1;
    let b = &good[random.below(good.len())].1;
    let mut v: Vec<i64> = a
        .iter()
        .zip(b)
        .map(|(x, y)| if random.below(2) == 0 { *x } else { *y })
        .collect();
    for _ in 0..1 + random.below(2) {
        let g = random.below(MATMUL.len());
        let values = MATMUL[g].values;
        let at = values.iter().position(|x| *x == v[g]).unwrap_or(0);
        v[g] = match random.below(5) {
            0 => values[random.below(values.len())],
            1 | 2 => values[(at + 1).min(values.len() - 1)],
            _ => values[at.saturating_sub(1)],
        };
    }
    v
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Returns the exit code.
pub fn run(kernel: &str, seconds: u64, version: &str) -> u8 {
    if kernel == "none" {
        let _ = fs::remove_file(winner_file());
        println!("forgotten: builds use the normal kernels again");
        return 0;
    }
    if kernel != "matmul" {
        eprintln!(
            "error: there is no kernel `{kernel}` to evolve; there is: matmul (and `none`, to forget what was found)"
        );
        return 2;
    }
    let folder = cache::root().join("evolve");
    if let Err(e) =
        fs::create_dir_all(&folder).and_then(|()| fs::write(folder.join("evolve.scep"), PROGRAM))
    {
        eprintln!("error: cannot write to {}: {e}", folder.display());
        return 101;
    }
    let mut search = Search {
        folder: folder.clone(),
        programs: HashMap::new(),
        numbers: String::new(),
        wrong: 0,
    };
    println!(
        "Looking for a faster matmul for {seconds} seconds. Close other programs, and plug the charger in."
    );
    let Some(normal) = search.measure(&None) else {
        eprintln!("error: the normal kernel cannot be measured");
        return 101;
    };
    println!("{normal:7.1} GFLOP/s  the normal kernel");
    let start = Instant::now();
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    // The first ones: what is usual for vectors of 32 and 64 bytes, and some of everything.
    let mut waiting: Vec<Vec<i64>> = vec![
        vec![6, 2, 1, 384, 4, 96],
        vec![4, 3, 1, 256, 4, 96],
        vec![12, 2, 1, 384, 2, 96],
    ];
    for _ in 0..3 {
        waiting.push(
            MATMUL
                .iter()
                .map(|g| g.values[random.below(g.values.len())])
                .collect(),
        );
    }
    let mut seen: HashMap<Vec<i64>, Option<f64>> = HashMap::new();
    let mut good: Vec<(f64, Vec<i64>)> = Vec::new();
    while start.elapsed() < Duration::from_secs(seconds) {
        let v = waiting.pop().unwrap_or_else(|| child(&good, &mut random));
        if seen.contains_key(&v) {
            if good.is_empty() && waiting.is_empty() {
                break;
            }
            continue;
        }
        let variant = Some(v.clone());
        let speed = search.measure(&variant);
        seen.insert(v.clone(), speed);
        let Some(speed) = speed else {
            println!("   wrong or not possible  {}", text(&variant));
            continue;
        };
        let record = good.first().is_none_or(|g| speed > g.0);
        if record {
            println!("{speed:7.1} GFLOP/s  {}", text(&variant));
        }
        good.push((speed, v));
        good.sort_by(|a, b| b.0.total_cmp(&a.0));
        good.truncate(6);
    }
    println!(
        "{} variants, {} programs, {} of them wrong or not possible",
        seen.len(),
        search.programs.len(),
        search.wrong
    );
    // The final: the best three and the normal kernel take turns. One lucky measurement does not win.
    let finalists: Vec<Variant> = std::iter::once(None)
        .chain(good.iter().take(3).map(|g| Some(g.1.clone())))
        .collect();
    let mut speeds: Vec<Vec<f64>> = vec![Vec::new(); finalists.len()];
    for turn in 0..9 {
        for i in 0..finalists.len() {
            let i = (i + turn) % finalists.len();
            if let Some(s) = search.measure(&finalists[i]) {
                speeds[i].push(s);
            }
        }
    }
    let _ = fs::remove_dir_all(&folder);
    let results: Vec<f64> = speeds
        .into_iter()
        .map(|s| if s.len() == 9 { median(s) } else { 0.0 })
        .collect();
    println!("the final, 9 turns, median:");
    for (v, s) in finalists.iter().zip(&results) {
        println!("{s:7.1} GFLOP/s  {:.3}x  {}", s / results[0], text(v));
    }
    let best = (1..results.len()).max_by(|a, b| results[*a].total_cmp(&results[*b]));
    match best.filter(|b| results[*b] >= LEAST * results[0]) {
        Some(b) => {
            let lines = format!("scepter {version}\n{}\n", flags(&finalists[b], true));
            let file = winner_file();
            if let Err(e) = fs::write(&file, lines) {
                eprintln!("error: cannot write {}: {e}", file.display());
                return 101;
            }
            println!(
                "Every build on this computer uses it from now on ({}).",
                file.display()
            );
            println!("`scepter tune --evolve none` forgets it.");
        }
        None => println!(
            "No variant is at least 3% faster, so nothing changes: the normal kernel is as good as it gets here."
        ),
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_its_own_flags_reach_the_c_compiler() {
        let v = Some(vec![6, 2, 1, 384, 4, 96]);
        assert_eq!(
            flags(&v, true),
            "-DSCT_MR=6 -DSCT_WIDE=2 -DSCT_STEPS=1 -DSCT_SET_DEPTH=384 -DSCT_SET_ROWS=4 -DSCT_SET_COLUMNS=96"
        );
        assert_eq!(flags(&v, false), "-DSCT_MR=6 -DSCT_WIDE=2 -DSCT_STEPS=1");
        assert_eq!(settings(&v), "depth=384,rows=4,columns=96");
        assert!(flags(&v, true).split(' ').all(is_known));
        for other in [
            "-DSCT_MR=1000",
            "-DSCT_MR=",
            "-DSCT_MR=6;x",
            "-DOTHER=6",
            "-fplugin=x",
            "-DSCT_SET_DEPTH=385",
            "",
        ] {
            assert!(!is_known(other), "{other}");
        }
    }

    #[test]
    fn children_are_made_of_known_values() {
        let mut random = Random(7);
        let good = vec![
            (1.0, vec![6, 2, 1, 384, 4, 96]),
            (0.9, vec![14, 3, 4, 640, 16, 384]),
        ];
        let mut others = 0;
        for _ in 0..1000 {
            let v = child(&good, &mut random);
            assert!(
                v.iter().zip(MATMUL).all(|(x, g)| g.values.contains(x)),
                "{v:?}"
            );
            others += usize::from(good.iter().all(|g| g.1 != v));
        }
        assert!(others > 500, "{others}");
    }
}
