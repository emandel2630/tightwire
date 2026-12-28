# ASIO driver ABI, host behaviour, licensing and Rust implementation

State as of 2026-12-24. The primary source is the current Steinberg SDK, **ASIO SDK 2.3.5 (zip dated 2026-12-10)**, which was downloaded and read directly. "SDK `path`" below means that file inside the zip at https://www.steinberg.net/asiosdk (redirects to `ASIO-SDK_2.3.5_2026-12-10.zip`). "SDK PDF" is `Steinberg ASIO SDK 2.3.pdf` in the same zip. Items marked **[tested here]** were compiled or run on this Linux machine during this research. Nothing was run on Windows or in a DAW.

## 1. COM/vtable ABI and registration

### Takeaway
IASIO is a C++ abstract class: 3 IUnknown slots, then 21 methods in a fixed order. Hosts create it with the CLSID passed as the IID. On x64 there is one calling convention. On x86 the 21 methods are `thiscall`, IUnknown is `stdcall` and the host callbacks are `cdecl`. The driver list must be in HKLM. Per-user registration of the list does not work with the SDK host code or JUCE.

### Cited Findings

**Vtable (slot order is declaration order)** — [SDK `common/iasiodrv.h`](https://www.steinberg.net/asiosdk)
```cpp
interface IASIO : public IUnknown            // slots 0-2: QueryInterface, AddRef, Release
{
/* 3*/ virtual ASIOBool init (void* sysHandle) = 0;
/* 4*/ virtual void getDriverName (char* name) = 0;      // max 32 bytes incl. terminating zero
/* 5*/ virtual ASIOInt32 getDriverVersion () = 0;
/* 6*/ virtual void getErrorMessage (char* string) = 0;  // max 124 bytes incl. terminating zero
/* 7*/ virtual ASIOError start () = 0;
/* 8*/ virtual ASIOError stop () = 0;
/* 9*/ virtual ASIOError getChannels (ASIOInt32* numInputChannels, ASIOInt32* numOutputChannels) = 0;
/*10*/ virtual ASIOError getLatencies (ASIOInt32* inputLatency, ASIOInt32* outputLatency) = 0;
/*11*/ virtual ASIOError getBufferSize (ASIOInt32* minSize, ASIOInt32* maxSize, ASIOInt32* preferredSize, ASIOInt32* granularity) = 0;
/*12*/ virtual ASIOError canSampleRate (ASIOSampleRate sampleRate) = 0;   // double by value
/*13*/ virtual ASIOError getSampleRate (ASIOSampleRate* sampleRate) = 0;
/*14*/ virtual ASIOError setSampleRate (ASIOSampleRate sampleRate) = 0;   // double by value
/*15*/ virtual ASIOError getClockSources (ASIOClockSource* clocks, ASIOInt32* numSources) = 0;
/*16*/ virtual ASIOError setClockSource (ASIOInt32 reference) = 0;
/*17*/ virtual ASIOError getSamplePosition (ASIOSamples* sPos, ASIOTimeStamp* tStamp) = 0;
/*18*/ virtual ASIOError getChannelInfo (ASIOChannelInfo* info) = 0;
/*19*/ virtual ASIOError createBuffers (ASIOBufferInfo* bufferInfos, ASIOInt32 numChannels, ASIOInt32 bufferSize, ASIOCallbacks* callbacks) = 0;
/*20*/ virtual ASIOError disposeBuffers () = 0;
/*21*/ virtual ASIOError controlPanel () = 0;
/*22*/ virtual ASIOError future (ASIOInt32 selector, void* opt) = 0;
/*23*/ virtual ASIOError outputReady () = 0;
};
```
(Slot numbers added here.)
- SDK 2.3.5 spells the integers `ASIOInt32` (`typedef int32_t ASIOInt32`) — [SDK `common/asio.h`](https://www.steinberg.net/asiosdk). The SDK PDF still documents `long` — [SDK PDF p.25, p.48](https://www.steinberg.net/asiosdk). `long` is 32-bit on Windows, so the binary layout is the same — [marquee-asio `abi.rs`](https://github.com/OffbeatDX/MarqueeLauncher/blob/HEAD/asio/marquee-asio/src/abi.rs).

**Calling conventions**
- x86 `__thiscall`: "The callee cleans the stack… The `this` pointer is passed via register ECX, and not on the stack." On "ARM, ARM64, and x64 machines, `__thiscall` is accepted and ignored by the compiler." — [Microsoft Learn](https://learn.microsoft.com/en-us/cpp/cpp/thiscall)
- WineASIO's source confirms the x86 case: "ASIO drivers (breaking the COM specification) use the Microsoft variety of thiscall calling convention which gcc is unable to produce." It uses `popl %eax / pushl %ecx / pushl %eax / jmp` thunks on i386 only — [wineasio `asio.c`](https://github.com/wineasio/wineasio/blob/master/asio.c)
- Two independent Rust drivers use the same split: `thiscall` for the 21 methods and `stdcall` for IUnknown on x86 — [winepipe `driver.rs`](https://github.com/mrquantumoff/winepipe/blob/HEAD/crates/pe/src/driver.rs), [marquee-asio `abi.rs`](https://github.com/OffbeatDX/MarqueeLauncher/blob/HEAD/asio/marquee-asio/src/abi.rs) (the latter also states callbacks are `cdecl` on x86).

**Instantiation and QueryInterface**
- The SDK host calls `CoCreateInstance (lpdrv->clsid, nullptr, CLSCTX_INPROC_SERVER, lpdrv->clsid, asiodrv)`: the CLSID is also the IID — [SDK `host/pc/asiolist.cpp`](https://www.steinberg.net/asiosdk). JUCE does the same inside `__try/__except` — [JUCE `juce_ASIO_windows.cpp`](https://github.com/juce-framework/JUCE/blob/master/modules/juce_audio_devices/native/juce_ASIO_windows.cpp)
- The returned pointer is blindly cast to `IASIO*`, so the IASIO vtable must be first in the object — [FlexASIO `cflexasio.cpp`](https://github.com/dechamps/FlexASIO/blob/master/src/flexasio/FlexASIO/cflexasio.cpp)
- The SDK sample's `NonDelegatingQueryInterface` accepts its own CLSID (named `IID_ASIO_DRIVER`) and otherwise defers to IUnknown. Exports: `DllGetClassObject`, `DllCanUnloadNow`, `DllRegisterServer`, `DllUnregisterServer` — [SDK `driver/asiosample/asiosmpl.cpp`, `asiosample.def`](https://www.steinberg.net/asiosdk)
- `ASIOInit()` calls `init(sysRef)`, then `getDriverName`, then `getDriverVersion`. If `init` returns 0 it calls `getErrorMessage` and returns `ASE_NotPresent` — [SDK `common/asio.cpp`](https://www.steinberg.net/asiosdk). JUCE tests `init(...) > 0` — [JUCE](https://github.com/juce-framework/JUCE/blob/master/modules/juce_audio_devices/native/juce_ASIO_windows.cpp). Return exactly 1 on success.

**Registry**
- Host enumeration opens only `HKEY_LOCAL_MACHINE\software\asio`. For each subkey it reads the `CLSID` value, finds `HKEY_CLASSES_ROOT\clsid\{…}\InprocServer32`, and skips the driver unless that DLL file exists. The display name is `Description`, falling back to the subkey name — [SDK `host/pc/asiolist.cpp`](https://www.steinberg.net/asiosdk). JUCE also opens `HKEY_LOCAL_MACHINE` `software\asio` — [JUCE](https://github.com/juce-framework/JUCE/blob/master/modules/juce_audio_devices/native/juce_ASIO_windows.cpp)
- Keys written by the SDK's `RegisterAsioDriver` — [SDK `common/register.cpp`](https://www.steinberg.net/asiosdk):
```
HKCR\CLSID\{clsid}                  (default) = <description>
HKCR\CLSID\{clsid}\InprocServer32   (default) = <full dll path>,  ThreadingModel = "Apartment"
HKLM\SOFTWARE\ASIO\<driver name>    CLSID = "{clsid}",  Description = <description>
```
- ThreadingModel: the SDK sample passes `"Apartment"` — [SDK `asiosmpl.cpp`](https://www.steinberg.net/asiosdk). FlexASIO uses `Both` — [FlexASIO `flexasio.rgs`](https://github.com/dechamps/FlexASIO/blob/master/src/flexasio/FlexASIO/flexasio.rgs)
- 32/64-bit: 64-bit entries go in `HKLM\Software\ASIO`, 32-bit in `HKLM\Software\Wow6432Node\ASIO`. "The CLSID of the driver can be identical for the 32-bit and the 64-bit driver." Both use `InprocServer32`; "There is no InprocServer64 value." With `DllRegisterServer`, Windows picks the right view. The SDK says a driver "is required to be available as 32-bit and 64-bit COM implementation" — [SDK PDF p.50, appendix G](https://www.steinberg.net/asiosdk)
- HKCR merges HKLM and HKCU `Software\Classes`, with HKCU winning on duplicates. Microsoft says the COM runtime ignores per-user configuration when an app runs with administrator rights and UAC is disabled — [Microsoft Learn](https://learn.microsoft.com/en-us/windows/win32/sysinfo/merged-view-of-hkey-classes-root). Microsoft's UAC note is broader: any process above Medium integrity ignores it — [Microsoft, per-user COM](https://learn.microsoft.com/en-us/previous-versions/bb756926(v=msdn.10))

### Inferences
- **HKCU:** the `SOFTWARE\ASIO\<name>` list entry needs HKLM, so installation needs administrator rights. The CLSID half could live in HKCU for normal processes, but would vanish for an elevated DAW. Put both in HKLM.
- Never let `QueryInterface` return `E_NOINTERFACE` for the driver's own CLSID.
- With `Apartment`, creation from an MTA thread asks COM for a proxy, and IASIO has no proxy/stub. `Both` avoids that, but then every method must tolerate any thread. Prefer `Both` with internal locking.
- Keep the driver name to 31 characters or fewer and the DLL path short and ASCII. The SDK host truncates names longer than 31 characters and uses ANSI registry and `OpenFile` calls.
- `ASIOInit` nulls its pointer without `Release` when `init` fails, so an object may outlive a failed `init`. Hold no device handles after failure.

### Gaps
- Whether closed-source DAWs (Live, Cubase, FL Studio, Reaper, Bitwig, Pro Tools) also read HKCU was not verified. One search found no evidence that any do.
- `regsvr32` behaviour and COM apartment marshalling were not tested on Windows.

## 2. Struct layouts and constants

### Takeaway
All structs use `#pragma pack(push, 4)`. On Windows, 64-bit values are `{hi, lo}` with **hi first**, and sample rate is an IEEE double. The SDK now ships static size asserts, and the Rust layouts below match them.

### Cited Findings

**Platform switches:** Windows sets `NATIVE_INT64 0` and `IEEE754_64FLOAT 1` — [SDK `common/asiosys.h`](https://www.steinberg.net/asiosdk). So `ASIOSamples` and `ASIOTimeStamp` are `struct { ASIOUInt32 hi; ASIOUInt32 lo; }` and `ASIOSampleRate` is `double`.

**Sizes asserted by the header** — [SDK `common/asio.h`](https://www.steinberg.net/asiosdk)

| Struct | x86 | x64 |
|---|---|---|
| ASIODriverInfo (host-side only; never crosses the IASIO vtable) | 168 | 172 |
| ASIOCallbacks | 16 | 32 |
| ASIOBufferInfo | 16 | 24 |
| ASIOChannelInfo | 52 | 52 |
| ASIOClockSource | 48 | 48 |
| ASIOTime | 148 | 148 |
| AsioTimeInfo | 48 | 48 |
| ASIOTimeCode | 84 | 84 |
| ASIOSamples, ASIOTimeStamp, ASIOSampleRate, ASIOInternalBufferInfo | 8 | 8 |
| ASIOInputMonitor | 20 | 20 |
| ASIOChannelControls | 48 | 48 |
| ASIOIoFormat | 512 | 512 |

**Declarations** (comments shortened) — [SDK `common/asio.h`](https://www.steinberg.net/asiosdk)
```c
typedef struct ASIODriverInfo { ASIOInt32 asioVersion; ASIOInt32 driverVersion; char name[32]; char errorMessage[124]; void* sysRef; } ASIODriverInfo;
typedef struct ASIOBufferInfo { ASIOBool isInput; ASIOInt32 channelNum; void* buffers[2]; } ASIOBufferInfo;
typedef struct ASIOChannelInfo { ASIOInt32 channel; ASIOBool isInput; ASIOBool isActive; ASIOInt32 channelGroup; ASIOSampleType type; char name[32]; } ASIOChannelInfo;
typedef struct ASIOClockSource { ASIOInt32 index; ASIOInt32 associatedChannel; ASIOInt32 associatedGroup; ASIOBool isCurrentSource; char name[32]; } ASIOClockSource;
typedef struct AsioTimeInfo { double speed; ASIOTimeStamp systemTime; ASIOSamples samplePosition; ASIOSampleRate sampleRate; ASIOUInt32 flags; char reserved[12]; } AsioTimeInfo;
typedef struct ASIOTimeCode { double speed; ASIOSamples timeCodeSamples; ASIOUInt32 flags; char future[64]; } ASIOTimeCode;
typedef struct ASIOTime { ASIOInt32 reserved[4]; struct AsioTimeInfo timeInfo; struct ASIOTimeCode timeCode; } ASIOTime;
typedef struct ASIOCallbacks {
  void (*bufferSwitch) (ASIOInt32 doubleBufferIndex, ASIOBool directProcess);
  void (*sampleRateDidChange) (ASIOSampleRate sRate);
  ASIOInt32 (*asioMessage) (ASIOInt32 selector, ASIOInt32 value, void* message, double* opt);
  ASIOTime* (*bufferSwitchTimeInfo) (ASIOTime* params, ASIOInt32 doubleBufferIndex, ASIOBool directProcess);
} ASIOCallbacks;
typedef struct ASIOInternalBufferInfo { ASIOInt32 inputSamples; ASIOInt32 outputSamples; } ASIOInternalBufferInfo;
```

**ASIOSampleType** — [SDK `common/asio.h`](https://www.steinberg.net/asiosdk)
```
ASIOSTInt16MSB=0  ASIOSTInt24MSB=1  ASIOSTInt32MSB=2  ASIOSTFloat32MSB=3  ASIOSTFloat64MSB=4
ASIOSTInt32MSB16=8  ASIOSTInt32MSB18=9  ASIOSTInt32MSB20=10  ASIOSTInt32MSB24=11
ASIOSTInt16LSB=16 ASIOSTInt24LSB=17 ASIOSTInt32LSB=18 ASIOSTFloat32LSB=19 ASIOSTFloat64LSB=20
ASIOSTInt32LSB16=24 ASIOSTInt32LSB18=25 ASIOSTInt32LSB20=26 ASIOSTInt32LSB24=27
ASIOSTDSDInt8LSB1=32 ASIOSTDSDInt8MSB1=33 ASIOSTDSDInt8NER8=40
```
**ASIOError** (the header sets -1000 and lets the rest count up; numbers cross-checked in [dasio `abi.rs`](https://github.com/zbynekdrlik/dasio/blob/HEAD/crates/asio-driver/src/abi.rs))
```
ASE_OK=0  ASE_SUCCESS=0x3f4847a0  ASE_NotPresent=-1000  ASE_HWMalfunction=-999  ASE_InvalidParameter=-998
ASE_InvalidMode=-997  ASE_SPNotAdvancing=-996  ASE_NoClock=-995  ASE_NoMemory=-994
```
**asioMessage selectors** (header sets 1 and counts up)
```
kAsioSelectorSupported=1 kAsioEngineVersion=2 kAsioResetRequest=3 kAsioBufferSizeChange=4 kAsioResyncRequest=5
kAsioLatenciesChanged=6 kAsioSupportsTimeInfo=7 kAsioSupportsTimeCode=8 kAsioMMCCommand=9 kAsioSupportsInputMonitor=10
kAsioSupportsInputGain=11 kAsioSupportsInputMeter=12 kAsioSupportsOutputGain=13 kAsioSupportsOutputMeter=14 kAsioOverload=15
```
**future() selectors** (header sets 1 and counts up, then explicit values)
```
kAsioEnableTimeCodeRead=1 kAsioDisableTimeCodeRead=2 kAsioSetInputMonitor=3 kAsioTransport=4 kAsioSetInputGain=5
kAsioGetInputMeter=6 kAsioSetOutputGain=7 kAsioGetOutputMeter=8 kAsioCanInputMonitor=9 kAsioCanTimeInfo=10
kAsioCanTimeCode=11 kAsioCanTransport=12 kAsioCanInputGain=13 kAsioCanInputMeter=14 kAsioCanOutputGain=15
kAsioCanOutputMeter=16 kAsioOptionalOne=17
kAsioSetIoFormat=0x23111961 kAsioGetIoFormat=0x23111983 kAsioCanDoIoFormat=0x23112004
kAsioCanReportOverload=0x24042012 kAsioGetInternalBufferSamples=0x25042012
```
**Flags:** `kSystemTimeValid=1, kSamplePositionValid=1<<1` (both "must always be valid"), `kSampleRateValid=1<<2, kSpeedValid=1<<3, kSampleRateChanged=1<<4, kClockSourceChanged=1<<5`; `kTcValid=1, kTcRunning=1<<1, kTcReverse=1<<2, kTcOnspeed=1<<3, kTcStill=1<<4, kTcSpeedValid=1<<8` — [SDK `common/asio.h`](https://www.steinberg.net/asiosdk)

**[tested here]** This Rust passes compile-time size checks against the SDK numbers on `i686-pc-windows-msvc`, `x86_64-pc-windows-msvc` and `x86_64-pc-windows-gnu` (rustc 1.101.0). Declarations follow [SDK `asio.h`](https://www.steinberg.net/asiosdk):
```rust
#[repr(C, packed(4))] pub struct BufferInfo { is_input: i32, channel: i32, buffers: [*mut c_void; 2] }
#[repr(C)]            pub struct Asio64    { hi: u32, lo: u32 }
#[repr(C, packed(4))] pub struct TimeInfo  { speed: f64, system_time: Asio64, sample_pos: Asio64, rate: f64, flags: u32, reserved: [u8; 12] }
#[repr(C, packed(4))] pub struct TimeCode  { speed: f64, tc_samples: Asio64, flags: u32, future: [u8; 64] }
#[repr(C, packed(4))] pub struct Time      { reserved: [i32; 4], info: TimeInfo, tc: TimeCode }   // info @16, tc @64
#[repr(C)]            pub struct ChannelInfo { channel: i32, is_input: i32, is_active: i32, group: i32, ty: i32, name: [u8; 32] }
#[repr(C)]            pub struct ClockSource { index: i32, assoc_channel: i32, assoc_group: i32, is_current: i32, name: [u8; 32] }
#[repr(C)]            pub struct Callbacks {                       // "C" == cdecl on x86
  buffer_switch: unsafe extern "C" fn(i32, i32),
  sample_rate_did_change: unsafe extern "C" fn(f64),
  asio_message: unsafe extern "C" fn(i32, i32, *mut c_void, *mut f64) -> i32,
  buffer_switch_time_info: unsafe extern "C" fn(*mut Time, i32, i32) -> *mut Time }
```

### Inferences
- `packed(4)` matters on x64: natural alignment would give ASIOTimeCode 88 bytes and ASIOTime 152. ASIOBufferInfo stays 24 either way, but the host's array may be only 4-byte aligned, so read and write it unaligned.
- Treat `asioMessage` and `bufferSwitchTimeInfo` as nullable (`Option<fn>`). FlexASIO checks `asioMessage` for null before use ([source](https://github.com/dechamps/FlexASIO/blob/master/src/flexasio/FlexASIO/flexasio.cpp)).

### Gaps
- None of these values was unverifiable. Implicit enum values are derived by counting from the header's explicit starts.

## 3. Runtime semantics

### Takeaway
Use `bufferSwitchTimeInfo` when the host says it supports it, answer `future()` with `ASE_SUCCESS` (never `ASE_OK`), and send reset requests from a non-audio thread. Return `ASE_OK` from `outputReady()` only if the driver really uses it. Several SDK doc rules are contradicted by the SDK's own sample.

### Cited Findings

**bufferSwitch / bufferSwitchTimeInfo**
- In `createBuffers`, ask `asioMessage(kAsioSupportsTimeInfo,0,0,0)`. If it returns 1, the host "now… expects the new callback bufferSwitchTimeInfo to be used instead of the old bufferSwitch method". The ASIOTime must stay valid until the callback returns — [SDK `asio.h`](https://www.steinberg.net/asiosdk)
- Hosts differ: the SDK host sample returns 1 — [SDK `hostsample.cpp`](https://www.steinberg.net/asiosdk). JUCE returns 0, so JUCE apps get plain `bufferSwitch` — [JUCE](https://github.com/juce-framework/JUCE/blob/master/modules/juce_audio_devices/native/juce_ASIO_windows.cpp). A driver must support both.
- `doubleBufferIndex` names the output half the host should start filling and the input half just filled. The other output half goes to hardware "regardless of whether it got filled in time or not". `directProcess`: "If in doubt… should be set to ASIOFalse" — [SDK `asio.h`](https://www.steinberg.net/asiosdk)
- FlexASIO's author reads this as: the input half is filled *before* the callback, and the output half has been fully sent *before* the callback — [ASIOUtil `BUFFERS.md`](https://github.com/dechamps/ASIOUtil/blob/HEAD/BUFFERS.md)
- Before the hardware starts, the driver issues one or more callbacks to fill its first output buffers, with silent inputs. In the SDK's example the first two share a system time — [SDK PDF p.8](https://www.steinberg.net/asiosdk)

**outputReady (slot 23)**
- If the driver must convert or copy host buffers, it would otherwise convert the *previous* buffer at switch time, "which increases the output latency by one block". With `outputReady` it can convert as soon as the host finishes, "reducing output latency by one block". Return `ASE_OK` only if that applies, else `ASE_NotPresent` to stop further calls. Adjust `getLatencies` depending on whether `outputReady` was ever called. The host may fail to call it in time under overload — [SDK `asio.h`](https://www.steinberg.net/asiosdk)
- Hosts probe it before `createBuffers`: SDK sample, JUCE and PortAudio all test `outputReady() == ASE_OK` once and then call it after each block — [SDK `hostsample.cpp`](https://www.steinberg.net/asiosdk), [JUCE](https://github.com/juce-framework/JUCE/blob/master/modules/juce_audio_devices/native/juce_ASIO_windows.cpp), [PortAudio `pa_asio.cpp`](https://github.com/PortAudio/portaudio/blob/master/src/hostapi/asio/pa_asio.cpp)
- FlexASIO adds one buffer to reported output latency until the host has called `outputReady`. It also must not wait forever: "Some applications (e.g. Max) will call stop() without calling outputReady() for the last bufferSwitch()" — [FlexASIO `flexasio.cpp`](https://github.com/dechamps/FlexASIO/blob/master/src/flexasio/FlexASIO/flexasio.cpp)

**getBufferSize**
- Granularity `-1` means powers of two from `minSize` to `maxSize`. If min == max, preferred must be equal and granularity should be 0 — [SDK `asio.h`](https://www.steinberg.net/asiosdk)
- JUCE treats any granularity >= 0 as at least 16, offers only multiples of it up to 6400, and always adds the preferred size. For negative values it lists powers of two within range — [JUCE](https://github.com/juce-framework/JUCE/blob/master/modules/juce_audio_devices/native/juce_ASIO_windows.cpp)
- WineASIO returns `-1` when the host may choose and `0` when fixed — [wineasio `asio.c`](https://github.com/wineasio/wineasio/blob/master/asio.c)

**getLatencies**
- Input latency is the age of the first input frame at the switch, usually one block plus device delay. Output latency is the time from the switch until the buffer now being filled starts to sound: one block if written directly to DMA, two or more if the driver latches or copies. Both include device FIFOs — [SDK `asio.h`](https://www.steinberg.net/asiosdk)
- The host must call it after `createBuffers`; if called earlier, "the driver should assume preferred buffer size" — [SDK PDF p.6](https://www.steinberg.net/asiosdk). Returning an error early broke NAudio — [FlexASIO #122](https://github.com/dechamps/FlexASIO/issues/122)
- `kAsioGetInternalBufferSamples` reports extra internal buffering that is already included in `getLatencies` — [SDK `asio.h`](https://www.steinberg.net/asiosdk)

**Position and time**
- Sample position resets to 0 at `start()`, is block-aligned, and should be 0 in the first callback — [SDK `asio.h`](https://www.steinberg.net/asiosdk)
- `systemTime` is in nanoseconds and "on windows, must be derived from timeGetTime()" — [SDK `asio.h`](https://www.steinberg.net/asiosdk). dasio keeps the `timeGetTime` epoch and wrap but uses QPC resolution — [dasio `systime.rs`](https://github.com/zbynekdrlik/dasio/blob/HEAD/crates/asio-driver/src/systime.rs)

**Notifications** (first ask `kAsioSelectorSupported` with the selector in `value`)
- `kAsioResetRequest`: the host closes and reopens the driver at a later safe time. The return value does not show whether it was accepted. `kAsioBufferSizeChange`: few hosts support it; use reset instead. `kAsioResyncRequest`: timestamps no longer valid. `kAsioLatenciesChanged`: host re-fetches latencies. `kAsioOverload`: dropout report — [SDK `asio.h`; SDK PDF p.9, p.30-32](https://www.steinberg.net/asiosdk)
- If the driver answers `ASE_SUCCESS` to `kAsioCanReportOverload`, "the host will switch off its own overload detection" and rely on the driver — [SDK PDF p.25](https://www.steinberg.net/asiosdk)
- JUCE treats buffer-size change, reset and resync all as a full reset, and only acknowledges `kAsioLatenciesChanged` — [JUCE](https://github.com/juce-framework/JUCE/blob/master/modules/juce_audio_devices/native/juce_ASIO_windows.cpp)

**ASE_SUCCESS vs ASE_OK:** for `future()`, "On success, ASE_SUCCESS must be returned (note: ASE_OK is *not* sufficient!)". Unknown selector: `ASE_InvalidParameter` — [SDK `asio.h`](https://www.steinberg.net/asiosdk). All other methods use `ASE_OK`.

**Threading**
- The driver normally creates its own callback thread. On Vista and later it "must be in the 'Pro Audio' class of MMCSS and [its] priority set to 'CRITICAL'"; the host "shall by no means alter these priorities" — [SDK PDF p.46](https://www.steinberg.net/asiosdk)
- An Antelope Audio developer reported that MMCSS demotes the thread to priority 1-7 after it exceeds its quota (below 64 samples at 192 kHz), and asked for registration to be optional. No Steinberg reply is shown — [Steinberg forum](https://forums.steinberg.net/t/make-mmcss-registration-optional-in-asio-host-applications/201817.md)
- After `stop()` returns, the driver "must in no case call the host's bufferSwitch() routine". `disposeBuffers()` implies stop — [SDK `asio.h`](https://www.steinberg.net/asiosdk)
- Re-entrancy: hosts call `getSamplePosition` and `outputReady` from inside the callback, and may call `stop`, `disposeBuffers` or `Release` there too. winepipe never holds its lock while calling the host or joining, and leaks buffers rather than freeing them under a running callback — [winepipe `DESIGN.md`](https://github.com/mrquantumoff/winepipe/blob/HEAD/docs/DESIGN.md)
- dsd-asio sends reset requests from a separate thread because a host may handle them synchronously and deadlock — [dsd-asio `driver.rs`](https://github.com/dunkfordyce/dsd-audio-tools/blob/HEAD/apps/dsd-asio/crates/dsd-asio-driver/src/driver.rs)

**controlPanel:** returns `ASE_NotPresent` if there is none; "Actually, the return code is ignored." Changes that need reconfiguration should go through `asioMessage` — [SDK `asio.h`](https://www.steinberg.net/asiosdk). A common pattern is launching a separate panel .exe — [uac1-asio](https://github.com/marcosbravin7/uac1-asio)

**SDK documentation versus SDK sample** — [SDK `asio.h` and `asiosmpl.cpp`](https://www.steinberg.net/asiosdk)

| Case | Documentation | Sample driver |
|---|---|---|
| Unknown `future()` selector | `ASE_InvalidParameter` | `ASE_NotPresent` |
| Bad channel in `createBuffers` | `ASE_InvalidMode` | `ASE_InvalidParameter` |
| `disposeBuffers` with nothing prepared | `ASE_InvalidMode` | `ASE_OK` |
| Position in first callback | 0 | one block (it increments first) |

**Known host quirks**

| Host | Observation | Source and strength |
|---|---|---|
| Cubase | Some devices fail unless the host reads latencies, creates dummy buffers and does a start/stop during open; JUCE copies this "because cubase does so". Expect an open/start/stop/dispose cycle before real use. | [JUCE comments](https://github.com/juce-framework/JUCE/blob/master/modules/juce_audio_devices/native/juce_ASIO_windows.cpp) |
| Cubase | "Release driver when application is in background" frees the driver on focus loss, so expect repeated teardown and reopen. | [Steinberg help](https://archive.steinberg.help/cubase_ai/v13/en/cubase_nuendo/topics/setting_up/setting_up_audio_vst_audio_system_r.html) |
| Cubase, Live, Max | Sometimes call `canSampleRate` while streaming. Exclusive-mode drivers cannot probe then and need a cached answer. | [FlexASIO FAQ](https://github.com/dechamps/FlexASIO/blob/master/FAQ.md) |
| Live, Pro Tools | "seem to initialize multiple ASIO drivers in parallel", which races for exclusive devices. Avoid grabbing the device in `init`. | [FlexASIO FAQ](https://github.com/dechamps/FlexASIO/blob/master/FAQ.md) (author's inference) |
| Live 12 | On a Rust driver at 64 samples: no missed blocks in the first run. In a heavy set, callbacks took up to 1.9 ms in steady play and 8.0 ms at song start/stop. | [dasio results](https://github.com/zbynekdrlik/dasio/blob/HEAD/docs/results/2026-11-10-mvp.md) (one site) |
| FL Studio | "Triple buffer" doubles latency versus the driver setting. "Mix in buffer switch" mixes inside the callback for lower latency but bypasses the underrun counter. | [FL Studio manual](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/envsettings_audio.htm) |
| Reaper | 6.12c crashed if `setSampleRate` failed ("Request sample rate" checked); described as a Reaper bug, not reproduced on 6.13. | [FlexASIO #79](https://github.com/dechamps/FlexASIO/issues/79), [#82](https://github.com/dechamps/FlexASIO/issues/82) |
| Reaper | Has ASIO thread priority ("driver default" recommended) and "Pre-zero output buffers" options. | [Cockos wiki](https://www.cockos.com/wiki/index.php/ASIO) |
| Pro Tools | Garbage audio with a non-power-of-two size; hang or AAE-9173 at 2048 or more; bad output with Int24, or when input and output sample types differ. Seen on versions from 2019 to 2020.9. | [#89](https://github.com/dechamps/FlexASIO/issues/89), [#90](https://github.com/dechamps/FlexASIO/issues/90), [#91](https://github.com/dechamps/FlexASIO/issues/91), [#87](https://github.com/dechamps/FlexASIO/issues/87) (driver author's analysis; Avid did not confirm) |
| REW | Creates a new driver instance and expects the sample rate set on the previous one to persist. | [dsd-asio source](https://github.com/dunkfordyce/dsd-audio-tools/blob/HEAD/apps/dsd-asio/crates/dsd-asio-driver/src/driver.rs) |

### Inferences
- Safest profile: one sample type for all channels (`ASIOSTInt32LSB` or `ASIOSTFloat32LSB`, not packed Int24), and power-of-two sizes with granularity -1. If hardware needs another size, expose it as a fixed size (min = max = preferred, granularity 0).
- Make `getSamplePosition` and `outputReady` lock-free. Answer `getLatencies`, `getSampleRate` and `canSampleRate` in any state after `init`.
- Rate-limit reset requests. JUCE users have hit [endless reopen loops](https://forum.juce.com/t/yamaha-steinberg-usb-asio-problems-since-july-commit/36685?page=2) with one vendor driver.
- Bound any wait for `outputReady` with a deadline.

### Gaps
- No Bitwig-specific quirk was found; [FlexASIO #123](https://github.com/dechamps/FlexASIO/issues/123) was a user configuration error.
- Which DAWs call `outputReady` or accept `bufferSwitchTimeInfo` is undocumented. dasio lists Live's use as "not recorded". Log these calls in the driver and test each host.
- Reaper's "Ignore ASIO reset messages" option could not be confirmed from documentation.

## 4. Licensing and trademark

### Takeaway
Since October 2025 the SDK is dual-licensed: GPLv3, or a free but signed proprietary agreement. A GPLv3 driver needs no signature. A closed-source driver using the SDK needs Steinberg's countersignature before any external release, including free betas. Clean-room headers are common, but their legal status is untested and Steinberg's text leans against them.

### Cited Findings

**History**
- 2.3.1 to 2.3.3 amended the licence text; "ASIO 2.3.4 - new DUAL licensing: Proprietary and GPVv3" [sic]; 2.3.5 updated the agreement and usage guidelines and added an FAQ — [SDK `changes.txt`](https://www.steinberg.net/asiosdk)
- 15 October 2025: Steinberg moved ASIO "from a sole proprietary license option to a dual licensing model", alongside OBS sponsorship — [Steinberg press release](https://ocl-steinberg-live.steinberg.net/_storage/asset/808575/storage/master/Press%20Release%20-%202025-10-15%20-%20OBS%20Partnership-%20EN.pdf)
- VST 3 went to MIT in the same month — [Sound on Sound](https://www.soundonsound.com/news/steinberg-adopt-mit-license-vst3). ASIO did not.
- 2.3.5 was announced on 10 December 2026 — [Steinberg forum](https://forums.steinberg.net/t/asio-2-3-5-sdk-released/1048398)

**What the licence says**
- "You may use the Software Development Kit according to either of these licenses as it is most appropriate for your project on a case-by-case basis (commercial or not)." Option (b) names "General Public License (GPL) Version 3", with no "or later" — [SDK `LICENSE.txt`](https://www.steinberg.net/asiosdk)
- `asio.h`, `iasiodrv.h`, `asio.cpp` and `register.cpp` are under that dual licence. The driver sample, `asiolist.cpp`, `asiodrivers.cpp` and `hostsample.cpp` carry a 3-clause BSD notice — [SDK file headers](https://www.steinberg.net/asiosdk)

**Proprietary route (Licensing Agreement 2.3.5)** — [SDK `Steinberg ASIO Licensing Agreement.pdf`](https://www.steinberg.net/asiosdk)
- Free: "non-royalty bearing" (§4). Unlimited term. Steinberg may terminate with 36 months' notice, with 6 months' notice if it offers a new agreement or SDK version, or immediately if a breach is not cured within 14 days (§9). German law, Hamburg courts (§10.6).
- The SDK may not be redistributed. §2.3 also bars "re-working any part of the SDK or ASIO specification (such as ASIO API, ASIO API calling sequences…) or reverse-engineering".
- The ASIO Compatible Logo or trademark notice is required on packaging, web pages, documentation, advertising and About boxes (§3). Licensees must document trademark use on request, unless products have under 1000 users and under 500 hardware units (§3.1.j).

**How to get it** — [SDK `README.md` FAQ](https://www.steinberg.net/asiosdk), also on the [Steinberg forum](https://forums.steinberg.net/t/asio-sdk-proprietary-licensing-faq/1044024)
- Needed for "both applications that act as an ASIO host and products implementing an ASIO driver". Individuals can sign in their own name. One agreement covers all the licensee's products.
- Email the signed PDF to sdklicenseagreements@steinberg.de. Do not chase within 30 days. Internal development may start first, but finish licensing "before distributing an ASIO-enabled build externally". Free betas count as distribution.
- Delays are widely reported: one thread is titled "No Response After 5 Weeks", another asks about a 4 November submission on 15 December 2026 — [forum index](https://forums.steinberg.net/c/developer/asio/104.md)

**Trademark** (applies under both licences if the name is used)
- Using the name is optional under GPLv3, "but, if used, must comply with Steinberg's official trademark rules". Non-compliance "does not affect your GPLv3 rights" — [SDK `README.md`](https://www.steinberg.net/asiosdk)
- Attribution: "ASIO is a registered trademark of Steinberg Media Technologies GmbH" — [SDK Usage Guidelines](https://www.steinberg.net/asiosdk)
- **The documents conflict on product names.** The README prohibits "Using 'ASIO' (or derivatives like 'ASIOi') in company or product names". The Usage Guidelines §6 allow plain-text compatibility forms such as "MyCoolEngine for ASIO" with the logo close by, and the agreement §3.1.h allows "ASIO compatible", "for ASIO" and similar. Derivatives such as "ASIOd" are banned (§13) — [SDK `README.md`, Usage Guidelines, Agreement](https://www.steinberg.net/asiosdk)

**What others do**

| Project | Approach | Licence |
|---|---|---|
| [WineASIO](https://github.com/wineasio/wineasio) | Own declarations with renamed structs; no SDK header | LGPL 2.1 (GUI GPL 2+) |
| [asio-sys / cpal](https://github.com/RustAudio/cpal/tree/master/asio-sys) (host side) | Downloads the SDK at build time and runs bindgen | Apache-2.0 for its own code |
| [azo](https://github.com/LastExceed/azo) (host side) | Rust, "does not use the SDK" | MIT |
| [FlexASIO](https://github.com/dechamps/FlexASIO), [ASIOTest](https://github.com/dechamps/ASIOTest) | Build downloads the SDK; notes that SDK terms apply separately | MIT for own code |
| [JUCE](https://github.com/juce-framework/JUCE/tree/master/modules/juce_audio_devices/native/asio) | Ships Steinberg's `asio.h`, `asiosys.h`, `iasiodrv.h` | Steinberg header in those files |
| [marquee-asio](https://github.com/OffbeatDX/MarqueeLauncher), [uac1-asio](https://github.com/marcosbravin7/uac1-asio) (drivers) | State that their ABI is clean-room | GPL-3.0; MIT/Apache-2.0 |
| [lad](https://github.com/alvin-wrn/lad) (driver, C99) | Own C vtable header | MIT |
| [dsd-asio](https://github.com/dunkfordyce/dsd-audio-tools), [sd90](https://github.com/NazEtner/sd90) (drivers) | Rust ABI, explicitly under the SDK's GPLv3 option | GPL-3.0 |

### Inferences
- **GPLv3 is the low-friction route for an open driver.** No agreement or logo duty applies if the ASIO name is only used within trademark rules. The whole DLL must then be GPLv3-compatible with source available. Whether a GPLv3 driver loaded into a closed DAW raises any issue is for a lawyer.
- **Do not claim "clean-room" for this project's work if it is based on these notes.** They quote the SDK headers directly. A real clean-room effort needs a separate author working only from non-SDK sources.
- Signing the proprietary agreement could weaken an independent-header position, because §2.3 restricts re-working the API.
- Name the product without "ASIO", and describe it as "compatible with ASIO" with the attribution.
- This is a reading of the documents, not legal advice.

### Gaps
- No court ruling or Steinberg statement was found on independently written ASIO headers. A December 2026 forum question about SDK-free use through NAudio had [no staff answer](https://forums.steinberg.net/t/asio-licensing-question-free-windows-app-using-asio-only-via-naudio-no-sdk-included/1049186).
- Trademark registration details per country were not checked.

## 5. Rust implementation, compared with C++

### Takeaway
Rust is viable. At least eight Rust ASIO drivers exist on GitHub, though all are young with few stars. `thiscall` is available on stable Rust for x86. For x64 only, windows-rs macros work; for x86 as well, write the vtable by hand. C++ remains the lower-risk path for host-compatibility history and SDK reuse.

### Cited Findings

**Existing Rust drivers** (repository state, December 2026)

| Project | What it is | Notes |
|---|---|---|
| [winepipe](https://github.com/mrquantumoff/winepipe) | Wine to PipeWire | Best 32+64-bit ABI reference; BSD-2-Clause; `catch_unwind` in every shim; own test host |
| [dasio](https://github.com/zbynekdrlik/dasio) | Dante network device | x64; GPL-3.0; published Ableton Live measurements |
| [uac1-asio](https://github.com/marcosbravin7/uac1-asio) | Behringer USB over WASAPI | x64; hand-written vtable; own test host; Live marked "Verified" |
| [dsd-asio](https://github.com/dunkfordyce/dsd-audio-tools) | Universal WASAPI | x64; README: "has not been tested against real DAWs yet"; its plan notes a VCV Rack smoke test |
| [marquee-asio](https://github.com/OffbeatDX/MarqueeLauncher) | Game-launcher audio driver | Handles x86 and x64 |
| [rwasio](https://github.com/SFINXVC/rwasio) | Wine to PipeWire | README: FL Studio loads, plays and records |
| [simple-matrix](https://github.com/Buronn/simple-matrix), [sd90](https://github.com/NazEtner/sd90) | Device mixer; WinUSB SD-90 | sd90 is x64 only |

- `asio-sys` and `azo` are host-side only. No general-purpose published crate for writing drivers was found.

**`thiscall` in Rust**
- `extern "thiscall"` is documented in the Rust Reference: "Only available on x86_32 targets. Corresponds to MSVC's `__thiscall`…" — [Rust Reference](https://doc.rust-lang.org/reference/items/external-blocks.html)
- **[tested here]** On stable 1.101.0 for `i686-pc-windows-msvc`, a `thiscall` function taking a double compiled to `movsd 4(%esp)` and `retl $8` (callee cleanup, `this` not on the stack). On x86_64 the same code fails with `error[E0570]: "thiscall" is not a supported ABI`, so it needs `cfg(target_arch)` — consistent with the [Rust Reference](https://doc.rust-lang.org/reference/items/external-blocks.html)

**windows-rs**
- `#[interface]` generates `unsafe extern "system"` methods — [windows-interface 0.101.0 `generation.rs`](https://docs.rs/crate/windows-interface/0.101.0/source/src/generation.rs). On x86 `"system"` is `stdcall` — [Rust Reference](https://doc.rust-lang.org/reference/items/external-blocks.html) — so the macro is wrong for 32-bit IASIO.
- **[tested here]** Declaring `#[interface("<driver CLSID>")]` makes the CLSID the IID. With `windows-core` 0.101.0 and `#[implement]`, `QueryInterface(CLSID)` succeeded and a raw vtable call returned the right values. This ran natively on Linux x86_64, not on Windows.

**Panics**
- Since Rust 1.81, "the non-unwind ABIs (e.g., "C") will now abort on uncaught unwinds" — [Rust blog](https://blog.rust-lang.org/2024/09/05/Rust-1.81.0/). In a driver DLL, that abort kills the DAW.
- winepipe, marquee-asio and dsd-asio therefore build with `panic = "unwind"` and wrap each entry point in `catch_unwind`; rwasio uses `panic = "abort"` — [marquee `Cargo.toml`](https://github.com/OffbeatDX/MarqueeLauncher/blob/HEAD/Cargo.toml), [rwasio `Cargo.toml`](https://github.com/SFINXVC/rwasio/blob/HEAD/Cargo.toml)

**Cross-compiling from Linux**

| Route | Status |
|---|---|
| cargo-xwin (`-msvc`) | `cargo install --locked cargo-xwin`, `rustup target add x86_64-pc-windows-msvc`, `cargo xwin build --target x86_64-pc-windows-msvc`; needs clang. Using it means accepting [Microsoft's CRT/SDK licence](https://go.microsoft.com/fwlink/?LinkId=2086102). MIT itself — [cargo-xwin 0.23.1](https://docs.rs/crate/cargo-xwin/0.23.1). Not run here. |
| mingw-w64 (`-gnu`) | Proven by winepipe for `x86_64` and `i686` ASIO DLLs, for Wine — [winepipe README](https://github.com/mrquantumoff/winepipe). Not run here (mingw not installed). |
| zig as linker (`-gnu`) | **[tested here]** Plain `zig cc` (ziglang 0.17.1) as linker **failed**: first on the `.def` argument, then with `unable to find dynamic system library "msvcrt"`. The Rust code itself compiled. cargo-zigbuild was not tried. |

**Real-time practice in the Rust drivers**
- uac1-asio: dedicated "Pro Audio" MMCSS threads "with zero heap allocations, zero locks, and zero I/O in the audio path"; lock-free `getSamplePosition` and `outputReady`; buffers freed only after the threads are joined — [README](https://github.com/marcosbravin7/uac1-asio), [`driver.rs`](https://github.com/marcosbravin7/uac1-asio/blob/HEAD/crates/uac1-asio/src/driver.rs)

### Inferences

| | Rust | C++ |
|---|---|---|
| SDK reuse | Rewrite or bindgen the ABI | Headers, sample driver and registration code used directly |
| x86 ABI | Hand-written vtable with `cfg` | Automatic with MSVC |
| COM | Easy for x64 with windows-rs | ATL or by hand |
| Failure mode | Panic is caught or aborts; the boundary is still `unsafe` | Memory corruption or an escaped exception |
| Concurrency | `Send`/`Sync` checks help with teardown races, but raw host pointers bypass them | Manual discipline |
| Real-time safety | No compiler guarantee against allocation or locking | Same |
| Track record with DAWs | Months, few users | Decades; FlexASIO and WineASIO (C) as references |

- Latency should not differ by language; it depends on the transport, buffering and scheduling.
- Suggested Rust layout: a `repr(C)` object with the vtable pointer first, a macro emitting `thiscall` or `system` shims (as in winepipe), `panic = "unwind"` plus `catch_unwind` returning `ASE_HWMalfunction` (and 0 for `init`), and `+crt-static` for `-msvc` builds.
- Ship x64 first. Add x86 only if 32-bit hosts matter, although the SDK text asks for both.

### Gaps
- No finished Rust DLL was linked or loaded on Windows in this research. Build one with cargo-xwin or on Windows before committing to a toolchain.
- ARM64 and ARM64EC were not investigated. Agreement 2.3.5 §1.6 does list Windows 11 arm64 as a supported platform.

## 6. Test tools

### Takeaway
ASIOTest is the best existing conformance test but is a library linked to the driver, not a standalone host. The SDK's `hostsample` is a console host that loads a registered driver by name. Several Rust projects have small hosts that load the DLL without registration, which suits CI.

### Cited Findings

| Tool | Headless | Loads the driver by | Notes |
|---|---|---|---|
| [ASIOTest](https://github.com/dechamps/ASIOTest) | Yes | `ASIOTest_RunTest(IASIO*, argc, argv)`; the caller passes an instance | Options: `--buffer-size-frames`, `--buffer-switch-count` (default 30), `--buffer-switch-delay-ms`, `--inhibit-output-ready`, `--input-channels`, `--output-channels`, `--playback-from-file`, `--record-to-file`, `--sample-rate`, `--open-control-panel`, `--log-mode`, `--verbose`. Returns 0 pass, 1 fail, 2 usage error. Needs the SDK and libsndfile. |
| [FlexASIOTest](https://github.com/dechamps/FlexASIO/blob/master/src/flexasio/FlexASIOTest/main.cpp) | Yes | Exported `CreateFlexASIO` | About 15 lines; template for a wrapper around your own driver |
| [SDK `hostsample`](https://www.steinberg.net/asiosdk) | Yes | HKLM registration and name (`ASIO_DRIVER_NAME` define) | Runs 20 s, writes silence, prints latencies, sizes and time info. SDK 2.3.5 adds CMake files. |
| [uac1 `asio-test-host`](https://github.com/marcosbravin7/uac1-asio/tree/HEAD/crates/asio-test-host) | Yes | `LoadLibraryW` + `DllGetClassObject`, or `--registered` | Has a `--subset` partial-channel pass; no admin needed in direct mode |
| [`dsd-asio-host`](https://github.com/dunkfordyce/dsd-audio-tools/tree/HEAD/apps/dsd-asio) | Yes | DLL directly | Reports callback timing and glitches |
| [winepipe `asiotest`](https://github.com/mrquantumoff/winepipe/tree/HEAD/crates/asiotest) | Yes | Runs under Wine | 32- and 64-bit; reports late and skipped blocks |

- A pass is not proof: FlexASIO warns that "a successful test run does not necessarily mean FlexASIO is not at fault", because real hosts can trigger other cases — [FlexASIO README](https://github.com/dechamps/FlexASIO/blob/master/README.md)

### Inferences
- Suggested ladder: layout asserts; ASIOTest through a small wrapper `.exe`; a direct-load host in CI (Wine can load it for ABI checks, not timing); `hostsample` against the registered driver; then manual runs in each DAW with call logging on.
- Add tests that ASIOTest does not obviously cover: `stop` or `Release` from inside a callback, `getLatencies` before `createBuffers`, a host that never calls `outputReady`, repeated open/close, and two instances at once.

### Gaps
- None of these tools was run here.
- No official Steinberg conformance suite was found. The SDK FAQ says there is no mandatory certification or approval process ([SDK `README.md` 04.3](https://www.steinberg.net/asiosdk)).
