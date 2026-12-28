//! Prints what each audio pin accepts, and how it behaves while streaming silence.
use tightwire::ks::*;
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::*;

fn stats(mut v: Vec<f64>) -> String {
    if v.is_empty() { return "none".into() }
    v.sort_by(|a, b| a.total_cmp(b));
    let q = |p: f64| v[((v.len() - 1) as f64 * p) as usize];
    format!("n={} min={:.3} p50={:.3} p99={:.3} max={:.3}", v.len(), v[0], q(0.5), q(0.99), v[v.len() - 1])
}

fn run(f: &Filter, p: &PinInfo, fmt: Format, frames: usize, notif: u32) -> Result<String, KsError> {
    let mut pin = Pin::create(f, p.id, p.render, fmt)?;
    pin.allocate(frames * 2 * fmt.frame_bytes(), notif)?;
    let got = pin.buf_bytes / fmt.frame_bytes();
    let ev = new_event()?;
    if notif > 0 { pin.register_event(ev.0)?; }
    if p.render { unsafe { std::ptr::write_bytes(pin.buf, 0, pin.buf_bytes) } }
    pin.set_state(STATE_ACQUIRE)?; pin.set_state(STATE_PAUSE)?; pin.set_state(STATE_RUN)?;
    let mut iv = Vec::new();
    if notif > 0 {
        let end = Instant::now() + Duration::from_millis(700);
        let mut last = None;
        while Instant::now() < end {
            if unsafe { WaitForSingleObject(ev.0, 100) }.0 != 0 { break }
            let t = Instant::now();
            if let Some(l) = last { iv.push((t - l as Instant).as_secs_f64() * 1e3) }
            last = Some(t);
        }
    } else { std::thread::sleep(Duration::from_millis(100)) }
    // Busy-poll the position to see its step size and what a read costs.
    let (mut steps, mut prev, mut reads) = (Vec::new(), pin.position()?, 0u32);
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(150) {
        let q = pin.position()?; reads += 1;
        if q != prev { steps.push(((q + got - prev) % got) as f64); prev = q }
    }
    let cost = 150_000.0 / reads as f64;
    let moved: f64 = steps.iter().sum();
    let r = format!("ask 2x{frames} got {got} frames wc={} reg={} {:?}\n        event ms: {}\n        pos step frames: {} | rate {:.0} Hz | {:.2} us/read",
        pin.write_combined, pin.has_register(), pin.hw_latency(), stats(iv), stats(steps), moved / 0.150, cost);
    Ok(r)
}

fn main() {
    let stream = std::env::args().any(|a| a == "--stream");
    unsafe {
        let mut idx = 0;
        let r = AvSetMmThreadCharacteristicsW(windows::core::w!("Pro Audio"), &mut idx);
        if let Ok(h) = r { let _ = AvSetMmThreadPriority(h, AVRT_PRIORITY_CRITICAL); } else { println!("MMCSS failed") }
    }
    for fi in filters() {
        println!("\n{} realtime={}", fi.path_str(), fi.realtime);
        let f = match Filter::open(&fi.path) { Ok(f) => f, Err(e) => { println!("  {e}"); continue } };
        let pins = match f.pins() { Ok(p) => p, Err(e) => { println!("  {e}"); continue } };
        for p in pins {
            println!("  pin {} {} instances {}/{}", p.id, if p.render { "render" } else { "capture" }, p.current, p.possible);
            for r in &p.ranges {
                println!("    {} ch<={} bits {}-{} rate {}-{}", if r.sub == SUBTYPE_PCM { "pcm".into() } else if r.sub == SUBTYPE_FLOAT { "float".into() } else { format!("{:?}", r.sub) },
                    r.max_channels, r.min_bits, r.max_bits, r.min_rate, r.max_rate);
            }
            if !fi.realtime || !stream { continue }
            let ch = p.ranges.iter().map(|r| r.max_channels).max().unwrap().min(8) as u16;
            let mut ok = None;
            'o: for channels in [2, ch] { for (container, valid) in [(32, 32), (32, 24), (24, 24), (16, 16)] {
                let fmt = Format { rate: 48000, channels, container, valid, float: false };
                match Pin::create(&f, p.id, p.render, fmt) {
                    Ok(_) => { println!("    accepts {fmt:?}"); ok.get_or_insert(fmt); if channels == ch { continue } }
                    Err(e) => { println!("    refuses {channels}ch {container}/{valid}: {e}"); if e.code == 22 || e.code == 170 { break 'o } }
                }
            } if ch == 2 { break } }
            let Some(fmt) = ok else { continue };
            for (n, notif) in [(16, 2), (32, 2), (48, 2), (64, 2), (128, 2), (240, 2), (512, 2), (1024, 0)] {
                match run(&f, &p, fmt, n, notif) { Ok(s) => println!("      [notif {notif}] {s}"), Err(e) => println!("      [notif {notif}] {n}: {e}") }
            }
        }
    }
}
