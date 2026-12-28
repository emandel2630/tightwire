//! Finds the kernel streaming pins behind the Windows default speakers and microphone.
use crate::engine::Route;
use crate::ks::*;
use windows::core::Interface;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

/// Path of the topology filter the default endpoint hangs off, plus its display name.
fn default_endpoint(flow: EDataFlow) -> Option<(String, String)> {
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let d = e.GetDefaultAudioEndpoint(flow, eConsole).ok()?;
        let name = d.OpenPropertyStore(STGM_READ).and_then(|s| s.GetValue(&windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName)).map(|v| v.to_string()).unwrap_or_default();
        let t: IDeviceTopology = d.Activate(CLSCTX_ALL, None).ok()?;
        let c = t.GetConnector(0).ok()?;
        let p = c.GetDeviceIdConnectedTo().ok()?;
        let s = p.to_string().ok()?;
        CoTaskMemFree(Some(p.0 as _));
        let _ = d.cast::<windows::core::IUnknown>();
        Some((s[s.find("\\\\?\\")?..].to_string(), name))
    }
}

pub struct Device { pub route: Route, pub name: String, pub ranges: Vec<Range> }

const FORMATS: [(u16, u16); 4] = [(32, 24), (32, 32), (24, 24), (16, 16)];

fn pick(render: bool, rate: u32) -> Result<Device, String> {
    let what = if render { "output" } else { "input" };
    let (topo, name) = default_endpoint(if render { eRender } else { eCapture }).ok_or(format!("No default {what} device"))?;
    let mut busy = false;
    for fi in filters().into_iter().filter(|f| f.realtime) {
        let Ok(f) = Filter::open(&fi.path) else { continue };
        if !f.connected_to(&topo) { continue }
        for p in f.pins().unwrap_or_default() {
            // Skip DSP loopback pins, which are capture pins on a render filter.
            if p.render != render || !p.ranges.iter().any(|r| (r.min_rate..=r.max_rate).contains(&rate)) { continue }
            let ch = p.ranges.iter().map(|r| r.max_channels).max().unwrap_or(2).clamp(1, 32) as u16;
            for channels in if ch > 2 { vec![ch, 2] } else { vec![ch] } { for (container, valid) in FORMATS {
                let format = Format { rate, channels, container, valid, float: false };
                match Pin::create(&f, p.id, render, format) {
                    Ok(_) => return Ok(Device { route: Route { path: fi.path.clone(), pin: p.id, format }, name, ranges: p.ranges }),
                    Err(e) => busy |= e.code == 22 || e.code == 170,
                }
            } }
        }
    }
    Err(if busy { format!("{name} is in use by another app") } else { format!("{name}: no usable {what} at {rate} Hz") })
}

/// Default output and input at `rate`. Runs on its own thread so the host's COM state is untouched.
pub fn defaults(rate: u32) -> (Result<Device, String>, Result<Device, String>) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let r = (pick(true, rate), pick(false, rate));
        CoUninitialize();
        r
    }).join().unwrap_or((Err("Device search failed".into()), Err("Device search failed".into())))
}
