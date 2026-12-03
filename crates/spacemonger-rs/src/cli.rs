use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::Ordering;
use std::time::Instant;

use spacemonger_core::{Kind, Scan, ScanOptions, SizeMode, format};

pub const USAGE: &str = "\
usage: spacemonger-rs [<path>] open the viewer, optionally scanning <path>
       spacemonger-rs --dump <path> [--top N] [--apparent] [--cross-fs]

  --dump <path>  scan <path> and print the largest entries
  --top N        how many entries to print (default 20)
  --apparent     measure file length instead of space on disk
  --cross-fs     enter directories on other filesystems";

struct DumpArgs {
    path: PathBuf,
    top: usize,
    mode: SizeMode,
    one_fs: bool,
}

fn parse(args: &[String]) -> Result<DumpArgs, String> {
    let mut path = None;
    let mut top = 20;
    let mut mode = SizeMode::Allocated;
    let mut one_fs = true;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--dump" => path = Some(it.next().ok_or("--dump needs a path")?.into()),
            "--top" => {
                top = it
                    .next()
                    .ok_or("--top needs a number")?
                    .parse()
                    .map_err(|_| "--top needs a number")?
            }
            "--apparent" => mode = SizeMode::Apparent,
            "--cross-fs" => one_fs = false,
            "-h" | "--help" => return Err(String::new()),
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(DumpArgs {
        path: path.ok_or("nothing to do")?,
        top,
        mode,
        one_fs,
    })
}

fn dump(a: DumpArgs) -> ExitCode {
    let start = Instant::now();
    let opts = ScanOptions {
        one_filesystem: a.one_fs,
        ..Default::default()
    };
    let scan = match Scan::start(&a.path, opts.clone()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("spacemonger-rs: {}: {e}", a.path.display());
            return ExitCode::FAILURE;
        }
    };
    let progress = std::sync::Arc::clone(&scan.progress);
    let tree = scan.wait();
    let elapsed = start.elapsed();
    let t = tree.read().expect("tree lock poisoned");

    let mut out = std::io::stdout().lock();
    match report(&mut out, &a, &t, &progress, elapsed) {
        Ok(()) => ExitCode::SUCCESS,
        // The reader went away (e.g. `| head`); that's not a failure.
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("spacemonger-rs: {e}");
            ExitCode::FAILURE
        }
    }
}

fn report(
    out: &mut impl Write,
    a: &DumpArgs,
    t: &spacemonger_core::Tree,
    progress: &spacemonger_core::Progress,
    elapsed: std::time::Duration,
) -> std::io::Result<()> {
    let root = t.node(spacemonger_core::ROOT);
    writeln!(
        out,
        "{}  {}  ({} files, {} dirs, {} unreadable, {} other-fs skipped, {} excluded)  scanned in {:.2?}",
        a.path.display(),
        format::size(root.size.get(a.mode)),
        format::count(progress.files.load(Ordering::Relaxed)),
        format::count(progress.dirs.load(Ordering::Relaxed)),
        format::count(progress.errors.load(Ordering::Relaxed)),
        format::count(progress.other_fs.load(Ordering::Relaxed)),
        format::count(progress.excluded.load(Ordering::Relaxed)),
        elapsed,
    )?;
    writeln!(out, "total bytes: {}", root.size.get(a.mode))?;
    writeln!(out)?;
    for id in t.largest(a.top, a.mode, true) {
        let n = t.node(id);
        let tag = match n.kind {
            Kind::File => "",
            Kind::Dir => "/",
            Kind::Other => "@",
        };
        writeln!(
            out,
            "{:>10}  {}{tag}",
            format::size(n.size.get(a.mode)),
            t.path(id).display()
        )?;
    }
    Ok(())
}

/// Run the command-line mode. `args` excludes the program name.
pub fn run(args: &[String]) -> ExitCode {
    match parse(args) {
        Ok(a) => dump(a),
        Err(msg) => {
            if !msg.is_empty() {
                eprintln!("spacemonger-rs: {msg}");
            }
            eprintln!("{USAGE}");
            if msg.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            }
        }
    }
}
