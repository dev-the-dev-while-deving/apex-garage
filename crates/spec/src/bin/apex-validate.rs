//! Check vehicle and part files: `apex-validate FILE...`
//! Prints errors, warnings and how many values are published, measured or estimated.
//! Exits with status 1 if any file has errors.
//! `apex-validate --ranges FILE...` instead prints the number ranges checked across the files, as Markdown.

use apex_spec::{
    parse_part, parse_vehicle, ranges_markdown, validate_part, validate_vehicle, Report, Severity,
};

fn main() {
    let mut files: Vec<String> = std::env::args().skip(1).collect();
    let ranges = files.first().is_some_and(|f| f == "--ranges");
    if ranges {
        files.remove(0);
    }
    if files.is_empty() {
        eprintln!("usage: apex-validate [--ranges] FILE...");
        std::process::exit(2);
    }
    let mut failed = false;
    let mut reports = Vec::new();
    for file in &files {
        let text = match std::fs::read_to_string(file) {
            Ok(t) => t,
            Err(e) => {
                println!("{file}: cannot read: {e}");
                failed = true;
                continue;
            }
        };
        let is_part = text.contains("\"apex-part/");
        let report = if is_part {
            parse_part(&text).map(|p| validate_part(&p))
        } else {
            parse_vehicle(&text).map(|v| validate_vehicle(&v))
        };
        match report {
            Ok(r) => {
                if !ranges {
                    print_report(file, &r);
                }
                failed |= !r.is_ok();
                reports.push(r);
            }
            Err(e) => {
                println!("{file}: {e}");
                failed = true;
            }
        }
    }
    if ranges {
        print!("{}", ranges_markdown(&reports));
    }
    std::process::exit(if failed { 1 } else { 0 });
}

fn print_report(file: &str, r: &Report) {
    let errors = r.errors().count();
    let warnings = r.warnings().count();
    let status = if errors > 0 { "FAIL" } else { "OK" };
    println!("{file}: {status} ({errors} errors, {warnings} warnings)");
    for i in &r.issues {
        let tag = if i.severity == Severity::Error {
            "error"
        } else {
            "warning"
        };
        println!("  {tag}: {}: {}", i.path, i.message);
    }
    let total = r.published + r.measured + r.estimated;
    if let Some(pct) = (100 * (r.published + r.measured)).checked_div(total) {
        println!(
            "  values: {} published, {} measured, {} estimated ({pct}% backed by a source)",
            r.published, r.measured, r.estimated
        );
    }
}
