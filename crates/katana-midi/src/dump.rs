//! `haze sysex-dump`: a read-only report of whatever amp is on USB, for adding models Haze
//! does not know yet (KATANA Mk1, Gen 3).
//!
//! Sends only requests: the Universal Identity Request and RQ1 reads of the MkII address map.
//! Never a DT1, so nothing on the amp changes (not even editor mode). Every reply is kept as raw
//! hex, because on an unknown model the point is to see what comes back, not to parse it.

use katana_core::map::PATCH_BLOCKS;
use katana_core::sysex::{self, SLOT_COUNT, SLOT_LABELS};
use midir::{Ignore, MidiInput, MidiOutput};
use std::fmt::Write as _;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ")
}

/// Everything that arrives until `quiet` passes with nothing new (or `max` in total).
fn collect(rx: &Receiver<Vec<u8>>, quiet: Duration, max: Duration) -> Vec<Vec<u8>> {
    let end = Instant::now() + max;
    let mut got = vec![];
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(quiet.min(left)) {
            Ok(m) => got.push(m),
            Err(_) => break,
        }
    }
    got
}

/// `port`: substring of the MIDI port name (default "KATANA"). `listen`: seconds of passive
/// listening at the end, for knob turns on the amp. Returns the report text.
pub fn sysex_dump(port: Option<&str>, listen: Duration) -> Result<String, String> {
    let want = port.unwrap_or("KATANA").to_uppercase();
    let mut r = String::new();
    let _ = writeln!(r, "# haze sysex-dump {} · {} {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH);
    let _ = writeln!(r, "# read-only: Identity Request + RQ1 reads, no DT1 sent");

    let mut inp = MidiInput::new("haze-dump").map_err(|e| e.to_string())?;
    inp.ignore(Ignore::None);
    let out = MidiOutput::new("haze-dump").map_err(|e| e.to_string())?;
    let _ = writeln!(r, "\n## ports");
    for p in inp.ports() {
        let _ = writeln!(r, "in   {}", inp.port_name(&p).unwrap_or_default());
    }
    for p in out.ports() {
        let _ = writeln!(r, "out  {}", out.port_name(&p).unwrap_or_default());
    }
    let pick = |n: String| n.to_uppercase().contains(&want);
    let ip = inp.ports().into_iter().find(|p| inp.port_name(p).map(pick).unwrap_or(false));
    let op = out.ports().into_iter().find(|p| out.port_name(p).map(pick).unwrap_or(false));
    let (Some(ip), Some(op)) = (ip, op) else {
        let _ = writeln!(r, "\nno MIDI port matching \"{want}\" (pass part of the port name as the second argument)");
        return Ok(r);
    };
    let _ = writeln!(r, "\n## using\n{}", out.port_name(&op).unwrap_or_default());

    let (tx, rx) = channel();
    let _in = inp
        .connect(&ip, "haze-dump-in", move |_, m, _| {
            let _ = tx.send(m.to_vec());
        }, ())
        .map_err(|e| e.to_string())?;
    let mut out = out.connect(&op, "haze-dump-out").map_err(|e| e.to_string())?;
    let mut send = |m: &[u8]| out.send(m).map_err(|e| e.to_string());

    let _ = writeln!(r, "\n## identity\n> {}", hex(&sysex::IDENTITY_REQUEST));
    send(&sysex::IDENTITY_REQUEST)?;
    let replies = collect(&rx, Duration::from_millis(600), Duration::from_secs(2));
    let mut dev = None;
    for m in &replies {
        let _ = writeln!(r, "< {}", hex(m));
        if let Some(i) = sysex::parse_identity_full(m) {
            let _ = writeln!(r, "  {}", i.hex());
            dev.get_or_insert(i.dev);
        }
    }
    if replies.is_empty() {
        let _ = writeln!(r, "(no reply)");
    }

    // The MkII map, read with the MkII model id. On another model some of these stay silent or
    // answer with different lengths, which is exactly what is worth seeing.
    let dev = dev.unwrap_or(0x10);
    let mut reads: Vec<(String, u32, u32)> = vec![("CURRENT_PATCH_NUMBER".into(), sysex::CURRENT_PATCH_NUMBER, 2)];
    for s in 0..SLOT_COUNT {
        reads.push((format!("name {}", SLOT_LABELS[s as usize]), sysex::user_patch(s), 16));
    }
    for b in PATCH_BLOCKS {
        reads.push((format!("TEMP {}", b.key), sysex::TEMP_PATCH + b.addr, b.len as u32));
    }
    let _ = writeln!(r, "\n## rq1 (model id {}, device {dev:02X})", hex(&sysex::MODEL_ID));
    let (mut silent, mut answered) = (0, 0);
    for (label, addr, size) in &reads {
        let m = sysex::rq1(dev, *addr, *size);
        let _ = writeln!(r, "> {label} @ {}", hex(&sysex::addr_bytes(*addr)));
        send(&m)?;
        let got = collect(&rx, Duration::from_millis(250), Duration::from_secs(1));
        if got.is_empty() {
            silent += 1;
            let _ = writeln!(r, "  (no reply)");
            // a model that ignores this id: stop after a few, the rest would be the same
            if silent >= 4 && answered == 0 {
                let _ = writeln!(r, "  … no replies to this model id, skipping the remaining reads");
                break;
            }
        } else {
            answered += 1;
        }
        for g in got {
            let _ = writeln!(r, "< {}", hex(&g));
        }
    }

    if !listen.is_zero() {
        let _ = writeln!(r, "\n## listen {} s (turn a knob, change a channel)", listen.as_secs());
        eprintln!("listening {} s: turn a knob or change a channel on the amp…", listen.as_secs());
        let got = collect(&rx, listen, listen);
        for g in &got {
            let _ = writeln!(r, "< {}", hex(g));
        }
        if got.is_empty() {
            let _ = writeln!(r, "(nothing)");
        }
    }
    Ok(r)
}
