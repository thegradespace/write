//! A pairing from the command line, for checking the server by hand with `curl` and `nc`.
//!
//! `pairing_harness <link-file> [--loopback] [--seconds N]` starts a pairing (on this computer's
//! network address, or with `--loopback` on 127.0.0.1), writes its link to `<link-file>` (the link
//! carries the token, so it is not printed), prints each event as it arrives, and stops after N
//! seconds (default 60) or when a line is typed on standard input.

use std::io::BufRead;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use wordcraft_pairing::{Event, Options, PadSetup, Pairing, Words};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let Some(link_file) = args.get(1) else {
        eprintln!("usage: pairing_harness <link-file> [--loopback] [--seconds N]");
        std::process::exit(2);
    };
    let loopback = args.iter().any(|a| a == "--loopback");
    let seconds = args.iter().position(|a| a == "--seconds").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok()).unwrap_or(60);
    let setup = PadSetup {
        groups: vec![
            ("Capitals".into(), ('A'..='Z').collect()),
            ("Lowercase".into(), ('a'..='z').collect()),
            ("Numbers".into(), ('0'..='9').collect()),
            ("Symbols".into(), ('!'..='~').filter(|c| !c.is_ascii_alphanumeric()).collect()),
        ],
        guides: [0.22, 0.42, 0.71, 0.88],
        pen: 0.0406,
        words: Words::default(),
    };
    let ip = if loopback { Some(IpAddr::V4(Ipv4Addr::LOCALHOST)) } else { wordcraft_pairing::lan_address() };
    let Some(ip) = ip else {
        eprintln!("no local network address");
        std::process::exit(1);
    };
    let pairing = Pairing::start_at(ip, setup, Options::default(), Arc::new(|| {})).expect("the pairing starts");
    std::fs::write(link_file, pairing.url()).expect("write the link file");
    println!("listening on {}", pairing.address());
    let typed = Arc::new(AtomicBool::new(false));
    let flag = typed.clone();
    std::thread::spawn(move || {
        let _ = std::io::stdin().lock().lines().next();
        flag.store(true, Ordering::SeqCst);
    });
    let end = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < end && !typed.load(Ordering::SeqCst) && !pairing.is_closed() {
        for event in pairing.events() {
            match event {
                Event::Character { ch, strokes } => {
                    println!("character {ch:?}: {} strokes, {} points", strokes.len(), strokes.iter().map(Vec::len).sum::<usize>())
                }
                other => println!("{other:?}"),
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    pairing.stop();
    println!("stopped; port closed");
}
