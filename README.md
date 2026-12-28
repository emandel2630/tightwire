# Tightwire

A low-latency Windows audio driver for ASIO hosts, written in Rust. The name is how it works: it
writes audio only just ahead of the point where the hardware reads. It runs inside the host and
writes straight into the sound card's DMA buffer through kernel streaming (WaveRT).
Early version: tested on one PC (Realtek codec behind Intel SST), and not yet inside a DAW.

## Build and install
    ./build.sh build --release                  # 64-bit, from WSL (needs VS Build Tools + Windows SDK)
    ARCH=x86 ./build.sh build --release --lib   # 32-bit
    ./build.sh test --lib
Then run `install.ps1` in PowerShell (asks for admin). `install.ps1 -Uninstall` removes it.

## Settings
`%APPDATA%\tightwire.ini`:

    mode=fast      ; polls the hardware: lowest latency, uses one CPU core. Default: balanced
    buffer=48      ; preferred size, 32-2048 in steps of 16. Default: 64

## How it works
- The host's buffer size is independent of the hardware's packet size.
- The hardware reads ahead of the position it reports, by an amount that grows with the ring. The
  engine asks the driver for that figure and uses the smallest ring and write lead that fit.
- Hardware timing is regular, Windows timers are not. Fast mode polls; balanced mode sleeps and
  carries one extra burst (1 ms) of lead. A glitch adds lasting margin.

## Measured on the development laptop
Callback to laptop microphone, output only, built-in speakers. Includes an unknown microphone delay,
so only the differences mean anything. Each start lands on a slightly different delay.

| Output | Runs | Delay |
|---|---|---|
| This driver, fast, 48 or 64 frames | 6 | 29-39 ms |
| This driver, balanced, 64 frames | 3 | 32-36 ms |
| Windows shared mode, raw, written late | 2 | 65-66 ms |
| Windows shared mode, raw | 2 | 69-70 ms |
| ASIO4ALL 2.15, 64 frames | 4 | 73-78 ms |

Most of what remains is probably the sound card's DSP and amplifier. `getLatencies` does not include it.

## Limits
- Uses the default Windows output and input; no control panel or device picker yet.
- Takes exclusive use of the device, and cannot start while another app is playing through it.
- Needs a WaveRT device. There is no WASAPI fallback.
- No clock-drift correction, so input and output must be on the same sound card.

## Tools
`bench.sh` runs any ASIO driver through the same test: `SPIN=50 ./bench.sh 3 us:64 a4a:64`.
It checks for damaged output. Latency figures are what each driver reports, not measurements.
`fetch.exe`, `probe.exe` and `loopback.exe` measure the hardware itself.

Research: `reports/`. Licence: GPL-3.0-only.
ASIO is a registered trademark of Steinberg Media Technologies GmbH.
