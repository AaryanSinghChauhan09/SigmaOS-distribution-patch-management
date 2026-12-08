#![forbid(unsafe_code)]
// SPDX-License-Identifier: GPL-3.0-or-later
//! sigmaos-patches — patch series CLI.
//!
//! Usage:
//!   sigmaos-patches scan <srcdir>    # list patches + applied state
//!   sigmaos-patches next <srcdir>    # next patch to apply
//!   sigmaos-patches check <srcdir>   # order violations
//!   sigmaos-patches stats <srcdir>

use distribution_patch_management as lib;
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: sigmaos-patches <scan|next|check|stats> <srcdir>");
        return ExitCode::from(2);
    }
    let root = Path::new(&args[2]);
    let patches = lib::scan(root);
    if patches.is_empty() {
        println!(
            "no patch dirs (.pc/ or debian/patches/) found under {}",
            root.display()
        );
        return ExitCode::SUCCESS;
    }
    match args[1].as_str() {
        "scan" => {
            for p in &patches {
                let state = if p.applied { "applied" } else { "pending" };
                let subj = p.subject.as_deref().unwrap_or("(no subject)");
                println!(
                    "{:<4} {:<24} {} — {}",
                    state,
                    p.name,
                    if p.format == lib::PatchFormat::Quilt {
                        "quilt"
                    } else {
                        "dep3"
                    },
                    subj
                );
            }
            let (a, t) = lib::stats(&patches);
            println!("# {a}/{t} applied");
            ExitCode::SUCCESS
        }
        "next" => match lib::next_to_apply(&patches) {
            Some(p) => {
                println!("{}", p.name);
                ExitCode::SUCCESS
            }
            None => {
                println!("all patches applied");
                ExitCode::SUCCESS
            }
        },
        "check" => {
            let v = lib::order_violations(&patches);
            if v.is_empty() {
                println!("series order OK");
                ExitCode::SUCCESS
            } else {
                for x in &v {
                    println!("VIOLATION {x}");
                }
                ExitCode::FAILURE
            }
        }
        "stats" => {
            let (a, t) = lib::stats(&patches);
            println!("applied: {a}");
            println!("total:   {t}");
            println!("pending: {}", t - a);
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("usage: sigmaos-patches <scan|next|check|stats> <srcdir>");
            ExitCode::from(2)
        }
    }
}
