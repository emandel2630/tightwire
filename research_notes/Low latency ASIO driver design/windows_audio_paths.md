# Windows low-latency audio paths from user mode: WaveRT kernel streaming, WASAPI exclusive, IAudioClient3

Status: December 2026. Method: documentation and source reading only. Nothing here was run or measured on hardware. Source revisions read: PortAudio 628552c (9 Dec 2026), microsoft/low-latency-audio 5bba76b (24 Dec 2026), Windows SDK headers 10.0.26100.0. "Cited Findings" are documented or read directly from source. "Inferences" are the researcher's own reasoning.

## 1. WaveRT kernel streaming (KS) from user mode

### Takeaway
A user-mode process can open the KS filter, create a pin, and have the driver map its cyclic audio buffer (and sometimes the position register) into the process. After that, moving samples needs no kernel call. The practical limits are what buffer size the driver accepts, how fast the thread wakes, and that the Windows audio engine must not already hold the pin.

### Cited Findings

**Call sequence (as PortAudio does it)**
1. Enumerate: `SetupDiGetClassDevs(&KSCATEGORY_AUDIO, NULL, NULL, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE)`, then `SetupDiEnumDeviceInterfaces`. Keep interfaces that have a `KSCATEGORY_RENDER` or `KSCATEGORY_CAPTURE` alias (`SetupDiGetDeviceInterfaceAlias`). A `KSCATEGORY_REALTIME` alias marks the filter as WaveRT; otherwise it is treated as WaveCyclic. Get the path with `SetupDiGetDeviceInterfaceDetailW`. — [PortAudio, pa_win_wdmks.c#L3085-L3300](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L3085-L3300)
2. Open the filter: `CreateFileW(path, GENERIC_READ|GENERIC_WRITE, 0, NULL, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL|FILE_FLAG_OVERLAPPED, NULL)`. — [PortAudio, pa_win_wdmks.c#L2945-L2975](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L2945-L2975)
3. All properties go through `DeviceIoControl(h, IOCTL_KS_PROPERTY, in, cbIn, out, cbOut, &ret, NULL)`. For variable-size properties, call once with `cbOut = 0` and accept `ERROR_INSUFFICIENT_BUFFER` or `ERROR_MORE_DATA`. — [PortAudio, pa_win_wdmks.c#L701-L742](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L701-L742)
4. Read `KSPROPSETID_Topology` connections and nodes from the filter. For each pin, read from `KSPROPSETID_Pin` (input struct `KSP_PIN`): COMMUNICATION (must be SINK or BOTH), DATAFLOW, INTERFACES (must include `KSINTERFACESETID_Standard`; looped streaming for WaveRT), MEDIUMS (must include `KSMEDIUMSETID_Standard` / DEVIO), DATARANGES, CINSTANCES. Endpoint names are found by following the pin's PHYSICALCONNECTION to the topology filter. — [PortAudio, pa_win_wdmks.c#L1314-L1560](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L1314-L1560)
5. Create the pin: `KsCreatePin` (ksuser.dll) with a `KSPIN_CONNECT` followed directly in memory by a `KSDATAFORMAT_WAVEFORMATEX`/`EXTENSIBLE`. PortAudio uses `PriorityClass = KSPRIORITY_NORMAL`, `PrioritySubClass = 1`, access `GENERIC_READ|GENERIC_WRITE`. — [PortAudio, pa_win_wdmks.c#L2097-L2180](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L2097-L2180); [Microsoft Learn: nf-ks-kscreatepin](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ks/nf-ks-kscreatepin)
6. Allocate the buffer with `BUFFER_WITH_NOTIFICATION` (NotificationCount = 2); if that fails, fall back to `BUFFER`. — [PortAudio, pa_win_wdmks.c#L2313-L2480](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L2313-L2480)
7. Query `HWLATENCY`. — [PortAudio, pa_win_wdmks.c#L4878-L5050](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L4878-L5050)
8. In event mode, call `REGISTER_NOTIFICATION_EVENT`. Then try `POSITIONREGISTER`; if it fails, use the `KSPROPERTY_AUDIO_POSITION` IOCTL (`PlayOffset` for render, `WriteOffset` for capture). — [PortAudio, pa_win_wdmks.c#L5125-L5170](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L5125-L5170); [PortAudio, pa_win_wdmks.c#L2489-L2696](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L2489-L2696)
9. Set state ACQUIRE, then PAUSE. Prime the render buffer, then RUN. Stop with PAUSE, STOP, `CloseHandle`. State is `KSPROPSETID_Connection` / `KSPROPERTY_CONNECTION_STATE` (id 0), `KSPROPERTY_TYPE_SET`. — [PortAudio, pa_win_wdmks.c#L2072-L2180](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L2072-L2180); [PortAudio, pa_win_wdmks.c#L5618-L5692](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L5618-L5692)

**Constants**

| Name | Value |
|---|---|
| `KSCATEGORY_AUDIO` | 6994AD04-93EF-11D0-A3CC-00A0C9223196 |
| `KSCATEGORY_RENDER` | 65E8773E-8F56-11D0-A3B9-00A0C9223196 |
| `KSCATEGORY_CAPTURE` | 65E8773D-8F56-11D0-A3B9-00A0C9223196 |
| `KSCATEGORY_REALTIME` | EB115FFC-10C8-4964-831D-6DCB02E6F23F |
| `KSPROPSETID_RtAudio` | A855A48C-2F78-4729-9051-1968746B9EEF |
| `KSPROPSETID_Audio` | 45FFAAA0-6E1B-11D0-BCF2-444553540000 |
| `KSPROPSETID_Pin` | 8C134960-51AD-11CF-878A-94F801C10000 |
| `KSPROPSETID_Topology` | 720D4AC0-7533-11D0-A5D6-28DB04C10000 |
| `KSPROPSETID_Connection` | 1D58C920-AC9B-11CF-A5D6-28DB04C10000 |
| `KSINTERFACESETID_Standard` | 1A8766A0-62CE-11CF-A5D6-28DB04C10000 |
| `KSMEDIUMSETID_Standard` | 4747B320-62CE-11CF-A5D6-28DB04C10000 |
| `IOCTL_KS_PROPERTY` | 0x002F0003 |
| `KSSTATE_` STOP / ACQUIRE / PAUSE / RUN | 0 / 1 / 2 / 3 |
| `KSINTERFACE_STANDARD_LOOPED_STREAMING` | 1 |

- These constants, the structs below and `KsCreatePin`/`KsCreatePin2` are already bound in the Rust `windows` crate, module `Win32::Media::KernelStreaming`. `KSPROPERTY` appears there as `KSIDENTIFIER`. — [windows-rs KernelStreaming](https://github.com/microsoft/windows-rs/blob/master/crates/libs/windows/src/Windows/Win32/Media/KernelStreaming/mod.rs)

**RtAudio property IDs and direction**

| ID | Property | Verb per docs | In / out | Since |
|---|---|---|---|---|
| 1 | BUFFER | Get | `KSRTAUDIO_BUFFER_PROPERTY` / `KSRTAUDIO_BUFFER` | Vista |
| 2 | HWLATENCY | Get | `KSPROPERTY` / `KSRTAUDIO_HWLATENCY` | Vista |
| 3 | POSITIONREGISTER | Get | `KSRTAUDIO_HWREGISTER_PROPERTY` / `KSRTAUDIO_HWREGISTER` | Vista |
| 4 | CLOCKREGISTER | Get | same as 3 | Vista |
| 5 | BUFFER_WITH_NOTIFICATION | Get | `..._WITH_NOTIFICATION` / `KSRTAUDIO_BUFFER` | Vista |
| 6, 7 | REGISTER / UNREGISTER_NOTIFICATION_EVENT | Get and Set | `KSRTAUDIO_NOTIFICATION_EVENT_PROPERTY` / NULL | Vista |
| 8 | QUERY_NOTIFICATION_SUPPORT | Get | `KSPROPERTY` / `BOOL` | Win 7 |
| 9 | PACKETCOUNT | Get | `KSPROPERTY` / `ULONG` | Win 10 |
| 10 | PRESENTATION_POSITION | Get | `KSPROPERTY` / `KSAUDIO_PRESENTATION_POSITION` | Win 10 |
| 11 | GETREADPACKET | Get | `KSPROPERTY` / `KSRTAUDIO_GETREADPACKET_INFO` | Win 10 |
| 12 | SETWRITEPACKET | Set | `KSPROPERTY` / `KSRTAUDIO_SETWRITEPACKET_INFO` | Win 10 |
| 13 | PACKETVREGISTER | (not documented in pages read) | `KSRTAUDIO_PACKETVREGISTER_PROPERTY` / `KSRTAUDIO_PACKETVREGISTER` | Win 10 1809 |

- Sources for the table: IDs in windows-rs, verbs in the property pages. — [windows-rs KernelStreaming](https://github.com/microsoft/windows-rs/blob/master/crates/libs/windows/src/Windows/Win32/Media/KernelStreaming/mod.rs); [Microsoft Learn: ksproperty-rtaudio-buffer](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/ksproperty-rtaudio-buffer); [Microsoft Learn: ksproperty-rtaudio-positionregister](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/ksproperty-rtaudio-positionregister); [Microsoft Learn: ksproperty-rtaudio-register-notification-event](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/ksproperty-rtaudio-register-notification-event); [Microsoft Learn: ksproperty-rtaudio-setwritepacket](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/ksproperty-rtaudio-setwritepacket); [Microsoft Learn: ksproperty-rtaudio-getreadpacket](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/ksproperty-rtaudio-getreadpacket)
- PortAudio sends POSITIONREGISTER with `KSPROPERTY_TYPE_SET`, although the docs list only Get. Copying PortAudio versus following the docs is therefore a real difference; try Get first, then Set. — [PortAudio, pa_win_wdmks.c#L2489-L2696](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L2489-L2696); [Microsoft Learn: ksproperty-rtaudio-positionregister](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/ksproperty-rtaudio-positionregister)

**Struct definitions (ksmedia.h, SDK 10.0.26100.0)**

```c
typedef struct { KSPROPERTY Property; PVOID BaseAddress; ULONG RequestedBufferSize; } KSRTAUDIO_BUFFER_PROPERTY;
typedef struct { KSPROPERTY Property; PVOID BaseAddress; ULONG RequestedBufferSize; ULONG NotificationCount; } KSRTAUDIO_BUFFER_PROPERTY_WITH_NOTIFICATION;
typedef struct { PVOID BufferAddress; ULONG ActualBufferSize; BOOL CallMemoryBarrier; } KSRTAUDIO_BUFFER;
typedef struct { ULONG FifoSize; ULONG ChipsetDelay; ULONG CodecDelay; } KSRTAUDIO_HWLATENCY;
typedef struct { KSPROPERTY Property; PVOID BaseAddress; } KSRTAUDIO_HWREGISTER_PROPERTY;
typedef struct { PVOID Register; ULONG Width; ULONGLONG Numerator; ULONGLONG Denominator; ULONG Accuracy; } KSRTAUDIO_HWREGISTER;
typedef struct { KSPROPERTY Property; HANDLE NotificationEvent; } KSRTAUDIO_NOTIFICATION_EVENT_PROPERTY;
typedef struct { ULONG PacketNumber; DWORD Flags; ULONG64 PerformanceCounterValue; BOOL MoreData; } KSRTAUDIO_GETREADPACKET_INFO;
typedef struct { ULONG PacketNumber; DWORD Flags; ULONG EosPacketLength; } KSRTAUDIO_SETWRITEPACKET_INFO;
typedef struct { PULONG64 CompletedPacketCount; PULONG64 CompletedPacketQPC; PULONG64 CompletedPacketHash; } KSRTAUDIO_PACKETVREGISTER;
typedef struct { KSDATARANGE DataRange; ULONG MaximumChannels, MinimumBitsPerSample, MaximumBitsPerSample,
                 MinimumSampleFrequency, MaximumSampleFrequency; } KSDATARANGE_AUDIO;
typedef struct { ULONG PossibleCount; ULONG CurrentCount; } KSPIN_CINSTANCES;
```
- A `...32` variant of the pointer-carrying RtAudio structs exists for 32-bit clients. Matching Rust layouts are published. — [windows-rs KernelStreaming](https://github.com/microsoft/windows-rs/blob/master/crates/libs/windows/src/Windows/Win32/Media/KernelStreaming/mod.rs)

**Buffer rules**
- Set `BaseAddress` to NULL. The buffer is virtually contiguous and directly accessible; closing the pin frees it. Failure codes: STATUS_UNSUCCESSFUL, STATUS_INSUFFICIENT_RESOURCES, STATUS_DEVICE_NOT_READY. — [Microsoft Learn: ksproperty-rtaudio-buffer](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/ksproperty-rtaudio-buffer)
- The requested size is not binding. The driver rounds up or down to a sample or hardware boundary, so always use `ActualBufferSize`. — [Microsoft Learn: ksproperty-rtaudio-buffer-with-notification](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/ksproperty-rtaudio-buffer-with-notification); [Microsoft Learn: ns-ksmedia-ksrtaudio_buffer_property_with_notification](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ksmedia/ns-ksmedia-ksrtaudio_buffer_property_with_notification)
- `NotificationCount` may only be 1 (end of buffer) or 2 (midpoint and end). — [Microsoft Learn: ns-ksmedia-ksrtaudio_buffer_property_with_notification](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ksmedia/ns-ksmedia-ksrtaudio_buffer_property_with_notification)
- `RequestedBufferSize` must be greater than 0. If allocation fails and the size is not a multiple of 128 bytes, PortAudio rounds up to LCM(128, nBlockAlign) and retries. — [PortAudio, pa_win_wdmks.c#L2313-L2480](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L2313-L2480)
- For WaveRT, PortAudio asks for 24-in-32-bit samples rather than packed 24-bit because of that 128-byte alignment. — [PortAudio, pa_win_wdmks.c#L4664-L4672](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L4664-L4672)
- `CallMemoryBarrier` is TRUE when the driver mapped the buffer write-combined (`MmWriteCombined`). — [Microsoft Learn: ns-ksmedia-ksrtaudio_buffer](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ksmedia/ns-ksmedia-ksrtaudio_buffer)
- Microsoft's sample driver rejects sizes not divisible by the notification count, trims to nBlockAlign, and maps the buffer `MmCached`. — [sysvad, minwavertstream.cpp](https://github.com/microsoft/Windows-driver-samples/blob/main/audio/sysvad/EndpointsCommon/minwavertstream.cpp)

**Position, clock and latency**
- Position and clock registers can each be mapped only once per pin instance. The mapping dies with the pin. The request fails if the hardware has no mappable register. Reading the mapped register avoids a user/kernel transition. — [Microsoft Learn: ksproperty-rtaudio-positionregister](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/ksproperty-rtaudio-positionregister); [Microsoft Learn: ksproperty-rtaudio-clockregister](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/ksproperty-rtaudio-clockregister)
- On split controller/codec designs the position register reports what the bus controller transferred, not what the DAC played. Codec delay must be added. — [Microsoft Learn: ksproperty-rtaudio-positionregister](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/ksproperty-rtaudio-positionregister)
- `Width` is 32 or 64 bits. For position registers `Accuracy` is in bytes. For clock registers it is in clock ticks, and the rate is `Numerator / Denominator`. — [Microsoft Learn: ns-ksmedia-ksrtaudio_hwregister](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ksmedia/ns-ksmedia-ksrtaudio_hwregister)
- `FifoSize` is in bytes; `ChipsetDelay` and `CodecDelay` are in 100 ns units, and `CodecDelay` is a best estimate. Query after the buffer is allocated. — [Microsoft Learn: ns-ksmedia-ksrtaudio_hwlatency](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ksmedia/ns-ksmedia-ksrtaudio_hwlatency); [Microsoft Learn: ksproperty-rtaudio-hwlatency](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/ksproperty-rtaudio-hwlatency)

**Packet interface (Windows 10 and later)**
- Packet size = buffer size / NotificationCount. PACKETCOUNT is the 1-based count of completed packets. If it reads 5, packets 0-4 are done, 5 is playing, and 6 should be written, at offset `(6 % NotificationCount) * packetSize`. It resets in KSSTATE_STOP. — [Microsoft Learn: ksproperty-rtaudio-packetcount](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/ksproperty-rtaudio-packetcount)
- Reason to use it: the event alone does not say which packet is playing, which matters after an underrun. — [Microsoft Learn: ksproperty-rtaudio-packetcount](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/ksproperty-rtaudio-packetcount)
- GETREADPACKET returns packet number, QPC time of the packet's first sample, and `MoreData`. It returns STATUS_DEVICE_NOT_READY if there is no new data. — [Microsoft Learn: ksproperty-rtaudio-getreadpacket](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/ksproperty-rtaudio-getreadpacket); [Microsoft Learn: ns-ksmedia-ksrtaudio_getreadpacket_info](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ksmedia/ns-ksmedia-ksrtaudio_getreadpacket_info)
- SETWRITEPACKET errors: STATUS_DATA_LATE_ERROR (packet already transferred or transferring), STATUS_DATA_OVERRUN (too far ahead), STATUS_INVALID_DEVICE_STATE (after end-of-stream). Re-read PACKETCOUNT to resynchronise. — [Microsoft Learn: nf-portcls-iminiportwavertoutputstream-setwritepacket](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/portcls/nf-portcls-iminiportwavertoutputstream-setwritepacket); [Microsoft Learn: ksproperty-rtaudio-packetcount](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/ksproperty-rtaudio-packetcount)
- sysvad accepts exactly one packet number: the current one before RUN, current + 1 while running. Anything else is late or overrun. — [sysvad, minwavertstream.cpp](https://github.com/microsoft/Windows-driver-samples/blob/main/audio/sysvad/EndpointsCommon/minwavertstream.cpp)
- PRESENTATION_POSITION returns `{u64PositionInBlocks, u64QPCPosition}`. — [Microsoft Learn: ksproperty-rtaudio-presentation-position](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/ksproperty-rtaudio-presentation-position); [windows-rs KernelStreaming](https://github.com/microsoft/windows-rs/blob/master/crates/libs/windows/src/Windows/Win32/Media/KernelStreaming/mod.rs)
- Microsoft says these DDIs mainly help DSP designs; "a standard HD Audio driver or other simple circular DMA buffer designs might not find much benefit". Support is optional for drivers. — [Microsoft Learn: low-latency-audio](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/low-latency-audio)

**PortAudio event versus polled mode**
- Buffer is always two halves of the host block size. The render handler writes the half the hardware is not in, using `(position + FifoSize) % size`. — [PortAudio, pa_win_wdmks.c#L4878-L5050](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L4878-L5050); [PortAudio, pa_win_wdmks.c#L6636-L6862](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L6636-L6862)
- Event mode waits on the registered event. Polled mode uses a waitable timer with period `max(period/5, 1)` ms whose APC sets the same event, then compares position to decide if a half is free. — [PortAudio, pa_win_wdmks.c#L5908-L6180](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L5908-L6180)
- The loop waits with timeout 0 first, then `WaitForMultipleObjectsEx(..., 50, TRUE)`. A device with no events for `max(8 x buffer, 100 ms)` is declared timed out. — [PortAudio, pa_win_wdmks.c#L5908-L6180](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L5908-L6180)
- Capture drains everything up to the current position into a ring buffer. In full duplex only the render event triggers the callback. — [PortAudio, pa_win_wdmks.c#L6636-L6862](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L6636-L6862); [PortAudio, pa_win_wdmks.c#L5908-L6180](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L5908-L6180)
- Thread: `AvSetMmThreadCharacteristics("Pro Audio")` plus priority CRITICAL. Only if that fails does it call `timeBeginPeriod(1)` and `THREAD_PRIORITY_TIME_CRITICAL`. — [PortAudio, pa_win_wdmks.c#L5560-L5616](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L5560-L5616)
- Barriers: a read barrier after sampling the capture position and before copying; a write barrier after filling render data; both are no-ops unless `CallMemoryBarrier` is TRUE. — [PortAudio, pa_win_wdmks.c#L6636-L6862](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L6636-L6862); [PortAudio, pa_win_wdmks.c#L4878-L5050](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L4878-L5050)
- With MSVC on x86/x64 those barriers are `_ReadBarrier`/`_WriteBarrier`, which the file itself notes are compiler barriers only. On ARM64 they are `__dmb(ISHLD)`/`__dmb(ISHST)`. — [PortAudio, pa_memorybarrier.h#L110-L127](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/common/pa_memorybarrier.h#L110-L127)

**Sharing and failure**
- `KsCreatePin` returning ERROR_BAD_COMMAND means the pin is occupied; ERROR_INVALID_PARAMETER means the format is not supported. — [PortAudio, pa_win_wdmks.c#L2097-L2180](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L2097-L2180)
- Many devices allow one pin instance. The Windows audio engine is itself a KS client, so KS usually fails while the engine is using the device. — [FlexASIO BACKENDS.md](https://github.com/dechamps/FlexASIO/blob/master/BACKENDS.md)

### Inferences
- **Barrier fix.** For a write-combined render buffer on x64, issue `_mm_sfence()` (Rust `_mm_sfence`) after writing. PortAudio's MSVC barrier emits no instruction, and write-combined stores are weakly ordered on x86. On ARM64 use a store barrier; `ISH` may not cover a non-coherent DMA observer, so consider `OSHST`. Read a mapped position register with a volatile load.
- **Do not copy two PortAudio details.** It checks `CreateFileW` against NULL instead of `INVALID_HANDLE_VALUE`. It also queries QUERY_NOTIFICATION_SUPPORT in `PinNew`, before the pin handle exists, so that query appears bound to fail and it falls through to trying both modes.
- **Computed x64 sizes** (for static asserts, not compiled): KSPROPERTY 24; BUFFER_PROPERTY and WITH_NOTIFICATION both 40; KSRTAUDIO_BUFFER 16; HWREGISTER_PROPERTY 32; HWREGISTER 40; NOTIFICATION_EVENT_PROPERTY 32; GETREADPACKET_INFO 24; SETWRITEPACKET_INFO 12; KSPIN_CONNECT 72; KSDATAFORMAT 64.
- **Data ranges.** Advance by `FormatSize` rounded up to 8 bytes, and expect attribute lists when `KSDATARANGE_ATTRIBUTES` is set. Data ranges are only a hint; the real format test is creating the pin.
- **Frame granularity under a 128-byte rule** (LCM(128, block align) / block align):

| Format | Block align | Smallest step |
|---|---|---|
| Stereo 16-bit | 4 B | 32 frames |
| Stereo 24-bit packed | 6 B | 64 frames |
| Stereo 24-in-32 or 32-bit | 8 B | 16 frames |
| 8-channel 32-bit | 32 B | 4 frames |

- **Where KS can beat WASAPI exclusive.** With a mapped position register you can use a larger ring and write only a small margin ahead of the hardware position, so latency is set by that margin rather than by half the buffer. PortAudio does not do this. On a USB device the "position" advances in transfer-sized steps, so the margin must cover those steps.
- **Packet mode costs latency.** A driver that only accepts current + 1 keeps you between one and two packets ahead, the same as double buffering.

### Gaps
- No trustworthy table of minimum WaveRT buffer sizes per driver (Realtek, inbox HDAudio, usbaudio2, vendor drivers) was found. It must be probed per device.
- It is not documented here whether every packet property is reachable from an ordinary user process on every driver. The docs describe the caller as "the OS".
- Requesting RAW mode through a KS pin needs a signal-processing-mode attribute on the data format. The exact layout was not researched.

## 2. WASAPI exclusive mode, event-driven

### Takeaway
Exclusive event mode bypasses the audio engine and gives two ping-pong buffers of one period each. The minimum comes from `GetDevicePeriod`; published examples cluster around 3 ms. It is simpler and safer than KS and should give similar latency at equal buffer sizes, but it cannot go below the period the system reports.

### Cited Findings

**Sequence**
1. `IMMDevice::Activate(IAudioClient)`; `GetDevicePeriod(&def, &min)`. The minimum applies to exclusive mode, the default to shared mode. — [Microsoft Learn: nf-audioclient-iaudioclient-getdeviceperiod](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient-getdeviceperiod)
2. `IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE, fmt, NULL)`. No conversion is done for you. — [Microsoft Learn: nf-audioclient-iaudioclient-initialize](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient-initialize); [M. van Eerde, comments](https://learn.microsoft.com/en-us/archive/blogs/matthew_van_eerde/sample-wasapi-exclusive-mode-event-driven-playback-app-including-the-hd-audio-alignment-dance)
3. `Initialize(EXCLUSIVE, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, d, d, fmt, NULL)`. Buffer duration and periodicity must be equal and nonzero, otherwise AUDCLNT_E_BUFDURATION_PERIOD_NOT_EQUAL. A period outside the device minimum and system maximum is clamped. — [Microsoft Learn: nf-audioclient-iaudioclient-initialize](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient-initialize)
4. `GetBufferSize`, `SetEventHandle`, `GetService(IAudioRenderClient)`, pre-fill one full buffer, `Start`. — [Microsoft Learn: nf-audioclient-iaudioclient-initialize](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient-initialize)
5. On each event: `GetBuffer(bufferFrames)`, fill, `ReleaseBuffer`. The request must be exactly the buffer size. `GetCurrentPadding` is unnecessary. — [Microsoft Learn: nf-audioclient-iaudioclient-initialize](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient-initialize); [Microsoft Learn: nf-audioclient-iaudiorenderclient-getbuffer](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudiorenderclient-getbuffer)

- Two buffers are allocated, each of the requested duration, and handed over alternately. Microsoft states latency "depends directly on the buffer size". — [Microsoft Learn: nf-audioclient-iaudioclient-initialize](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient-initialize)

**Alignment recovery**

```c
hr = client->Initialize(EXCLUSIVE, EVENTCALLBACK, d, d, fmt, NULL);
if (hr == AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED) {           // 0x88890019
    UINT32 n; client->GetBufferSize(&n);                 // next aligned size, in frames
    client->Release();                                   // must release and re-activate
    d = (REFERENCE_TIME)((10000.0 * 1000 / fmt->nSamplesPerSec * n) + 0.5);
    device->Activate(..., &client);
    hr = client->Initialize(EXCLUSIVE, EVENTCALLBACK, d, d, fmt, NULL);
}
```
- This error only occurs for exclusive plus event-driven streams, Windows 7 and later. Steps and formula are from the docs. — [Microsoft Learn: nf-audioclient-iaudioclient-initialize](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient-initialize)
- Ignoring the error does not work: every later call except `GetBufferSize` fails. — [M. van Eerde, comments](https://learn.microsoft.com/en-us/archive/blogs/matthew_van_eerde/sample-wasapi-exclusive-mode-event-driven-playback-app-including-the-hd-audio-alignment-dance)
- Cause: HD Audio uses 128-byte aligned buffers. Example: a 3 ms request (30000 hns, 144 frames) became 33333 hns, 160 frames. — [M. van Eerde](https://matthewvaneerde.wordpress.com/2009/04/03/sample-wasapi-exclusive-mode-event-driven-playback-app-including-the-hd-audio-alignment-dance/)
- Convert back to frames with +0.5 rounding. Truncation turns 160 frames at 44.1 kHz into 159. — [M. van Eerde, comments](https://learn.microsoft.com/en-us/archive/blogs/matthew_van_eerde/sample-wasapi-exclusive-mode-event-driven-playback-app-including-the-hd-audio-alignment-dance)
- PortAudio pre-aligns to 128 bytes and to 8 frames in exclusive mode. — [PortAudio, pa_win_wasapi.c#L1059-L1085](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wasapi/pa_win_wasapi.c#L1059-L1085)

**Observed minimum periods**
- 3 ms / 132 frames at 44.1 kHz was "the minimum allowed" on a generic USB speaker using the inbox USB driver. — [Microsoft Q&A 832677](https://learn.microsoft.com/en-gb/answers/questions/832677/wasapi-exclusive-mode-audio-becomes-distorted-at-l)
- About 2.66 to 3.33 ms across several devices including USB DACs and HDMI, per a GStreamer bug report (seen only as a search summary, not opened). — [GNOME Bugzilla 793289](https://bugzilla.gnome.org/show_bug.cgi?id=793289)
- "Latencies in the single-digit milliseconds have been observed" in exclusive mode. — [FlexASIO BACKENDS.md](https://github.com/dechamps/FlexASIO/blob/master/BACKENDS.md)

**Known fault**
- With the inbox USB audio driver, event mode at 132 frames can degrade after minutes to hours: callback interval goes from 3 ms to 9 ms and audio distorts until the stream restarts. A second developer reproduced it in 2025. Reported workarounds: detect the slowdown with `IAudioClock::GetPosition` and restart, or use timer-driven mode. No Microsoft response was found. — [Microsoft Q&A 832677](https://learn.microsoft.com/en-gb/answers/questions/832677/wasapi-exclusive-mode-audio-becomes-distorted-at-l)

**Format, raw, offload**
- HD Audio drivers tend to accept 24-in-32 and USB drivers packed 24-bit; probe both. For 24-in-32 use `wBitsPerSample = 32`, `wValidBitsPerSample = 24`. — [M. van Eerde, comments](https://learn.microsoft.com/en-us/archive/blogs/matthew_van_eerde/sample-wasapi-exclusive-mode-event-driven-playback-app-including-the-hd-audio-alignment-dance)
- `AUDCLNT_STREAMOPTIONS_RAW` skips processing except "endpoint specific, always-on processing in the APO, driver, and hardware". It requires `System.Devices.AudioDevice.RawProcessingSupported`. — [Microsoft Learn: ne-audioclient-audclnt_streamoptions](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/ne-audioclient-audclnt_streamoptions); [Microsoft Learn: audio-signal-processing-modes](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/audio-signal-processing-modes)
- Offload streams go to a hardware audio engine instead of the software one. Microsoft's low-latency sample says "low latency offload is not supported", so offload is not a low-latency route. — [Microsoft Learn: hardware-offloaded-audio-processing](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/hardware-offloaded-audio-processing); [Microsoft Learn: low-latency-audio](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/low-latency-audio)

**KS compared with exclusive**
- Dechamps: results should be similar in principle; WASAPI is simpler; KS is more direct and "will typically provide access to underlying hardware buffer sizes that WASAPI Exclusive would not use internally". — [FlexASIO BACKENDS.md](https://github.com/dechamps/FlexASIO/blob/master/BACKENDS.md)
- With WaveRT drivers, exclusive mode shares the hardware buffer directly with the app, so no system step is needed to move data. USB devices still rely on system software to copy data. — [Microsoft Learn: exclusive-mode-streams](https://learn.microsoft.com/en-us/windows/win32/coreaudio/exclusive-mode-streams)

**Key error codes** (`0x88890000 | n`)

| Code | Name | Meaning / action |
|---|---|---|
| 0x004 | DEVICE_INVALIDATED | Device gone or reconfigured; rebuild |
| 0x008 | UNSUPPORTED_FORMAT | Try another container or rate |
| 0x00A | DEVICE_IN_USE | Another exclusive client, or shared use with preemption off |
| 0x00E | EXCLUSIVE_MODE_NOT_ALLOWED | User disabled exclusive use |
| 0x013 | BUFDURATION_PERIOD_NOT_EQUAL | Make the two arguments equal |
| 0x016 | BUFFER_SIZE_ERROR | Duration out of range |
| 0x017 | CPUUSAGE_EXCEEDED | Processing overran repeatedly |
| 0x018 | BUFFER_ERROR | No packet available; wait for next pass |
| 0x019 | BUFFER_SIZE_NOT_ALIGNED | Alignment recovery above |
| 0x020 | INVALID_DEVICE_PERIOD | Period out of range or not a multiple |
| 0x026 | RESOURCES_INVALIDATED | Stream suspended or disconnected |
| 0x028 / 0x029 | ENGINE_PERIODICITY_LOCKED / ENGINE_FORMAT_LOCKED | IAudioClient3 only |

- Meanings from the method documentation; values from audioclient.h, SDK 10.0.26100.0. — [Microsoft Learn: nf-audioclient-iaudioclient-initialize](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient-initialize); [Microsoft Learn: nf-audioclient-iaudioclient3-initializesharedaudiostream](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient3-initializesharedaudiostream); [Microsoft Learn: nf-audioclient-iaudiorenderclient-getbuffer](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudiorenderclient-getbuffer)

### Inferences
- Output buffering at a 3 ms period is roughly 3 to 6 ms (one buffer playing, one queued), plus FIFO, transport and converter delay. Round trip adds one capture period plus the same fixed delays.
- At equal buffer sizes with two halves, KS and exclusive mode have the same buffering delay. KS wins only by getting a smaller buffer or by writing closer to the hardware position.
- Exclusive mode is the better default. Keep KS as an opt-in path.

### Gaps
- No controlled measurement of KS against WASAPI exclusive on the same device and buffer size was found.
- How Windows derives the exclusive minimum from the driver's packet-size constraints is not documented in the sources read.
- Whether the USB event-mode fault is fixed in current Windows 11 is unknown.

## 3. IAudioClient3 low-latency shared mode

### Takeaway
IAudioClient3 lets a shared stream run the audio engine below 10 ms, but only as low as the driver declares. The inbox HD Audio driver supports 128 to 480 frames (2.66 to 10 ms at 48 kHz). 48-frame periods are legal in the API, but no source confirmed them on common hardware at 48 kHz.

### Cited Findings

**Sequence**
1. Activate `IAudioClient3` (IID 7ED4EE07-8E67-4CD4-8C1A-2B7A5987AD42; IID as defined in PortAudio). — [PortAudio, pa_win_wasapi.c](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wasapi/pa_win_wasapi.c)
2. `SetClientProperties` first (category, RAW, MATCH_FORMAT). The returned periods depend on these properties. — [Microsoft Learn: nf-audioclient-iaudioclient3-getsharedmodeengineperiod](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient3-getsharedmodeengineperiod)
3. `GetMixFormat`, then `GetSharedModeEnginePeriod(fmt, &def, &fund, &min, &max)`. — [Microsoft Learn: low-latency-audio](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/low-latency-audio)
4. `InitializeSharedAudioStream(AUDCLNT_STREAMFLAGS_EVENTCALLBACK, period, fmt, NULL)`. The period must be a multiple of `fund` within `[min, max]`. EVENTCALLBACK is the only supported stream flag, and you cannot choose a buffer size. — [Microsoft Learn: nf-audioclient-iaudioclient3-initializesharedaudiostream](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient3-initializesharedaudiostream)
5. `SetEventHandle`, `GetService`, `Start`. On each event use `GetBufferSize() - GetCurrentPadding()`. — [Microsoft Learn: nf-audioclient-iaudioclient-initialize](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient-initialize)

- Documentation example at 44.1 kHz: default 448, fundamental 4, minimum 48, maximum 448 frames. This is an illustration, not a statement about a real driver. — [Microsoft Learn: nf-audioclient-iaudioclient3-getsharedmodeengineperiod](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient3-getsharedmodeengineperiod)

**Which drivers go below 10 ms**
- Inbox HDAudio: 128 frames (2.66 ms) to 480 frames (10 ms) at 48 kHz. Microsoft's own instructions for testing are to replace the vendor codec driver with "High Definition Audio Device". — [Microsoft Learn: low-latency-audio](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/low-latency-audio)
- Not all systems support small buffers; it needs updated drivers and is the OEM's decision. — [Microsoft Learn: low-latency-audio](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/low-latency-audio)
- Drivers declare limits with `DEVPKEY_KsAudio_PacketSize_Constraints2` {9404F781-7191-409B-8B0B-80BF6EC229AE}, 2 (Windows 10 1607 and later), giving a minimum packet period, byte alignment, and per-mode limits. — [Microsoft Learn: low-latency-audio](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/low-latency-audio); [Microsoft Learn: ns-ksmedia-_ksaudio_packetsize_constraints2](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ksmedia/ns-ksmedia-_ksaudio_packetsize_constraints2)
- sysvad declares a 2 ms minimum. — [sysvad, minipairs.h](https://github.com/microsoft/Windows-driver-samples/blob/main/audio/sysvad/TabletAudioSample/minipairs.h)
- Microsoft's new USB Audio Class 2 driver source declares 2 ms (96 frames at 48 kHz) with 4-byte alignment for RAW and DEFAULT. — [MS low-latency-audio, CircuitHelper.cpp#L49-L79](https://github.com/microsoft/low-latency-audio/blob/5bba76b379a57a0673b2484aff3197d3d63c63ba/src/uac2-driver/CircuitHelper.cpp#L49-L79)
- One developer saw a fixed 10 ms until a driver update, after which the minimum was 128 frames (search summary; page could not be opened). — [Stack Overflow 37468283](https://stackoverflow.com/questions/37468283/how-to-get-below-10ms-latency-using-wasapi-shared-mode)

**Engine behaviour**
- Windows 10 and later add 1.3 ms of engine latency on render and about 0 ms on capture. — [Microsoft Learn: low-latency-audio](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/low-latency-audio)
- If one app asks for a small period, every app on that endpoint and mode moves to it, and the engine returns to 10 ms when that app stops. — [Microsoft Learn: low-latency-audio](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/low-latency-audio)
- AUDCLNT_E_ENGINE_PERIODICITY_LOCKED or ENGINE_FORMAT_LOCKED means another client fixed the period or format. Use `GetCurrentSharedModeEnginePeriod`, whose result is only valid at that instant. — [Microsoft Learn: nf-audioclient-iaudioclient3-initializesharedaudiostream](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient3-initializesharedaudiostream); [Microsoft Learn: nf-audioclient-iaudioclient3-getcurrentsharedmodeengineperiod](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient3-getcurrentsharedmodeengineperiod)
- For small buffers Windows enters a mode that protects the audio threads and driver-registered interrupts. For WASAPI apps this covers only work items submitted through the Real-Time Work Queue API (or MFCreateMFByteStreamOnStreamEx) tagged "Audio" or "ProAudio". — [Microsoft Learn: low-latency-audio](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/low-latency-audio)
- FlexASIO's docs say only exclusive backends can go below 10 ms. That conflicts with Microsoft's IAudioClient3 documentation. — [FlexASIO BACKENDS.md](https://github.com/dechamps/FlexASIO/blob/master/BACKENDS.md); [Microsoft Learn: low-latency-audio](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/low-latency-audio)

### Inferences
- The FlexASIO statement describes the ordinary shared path. The PortAudio source searched contains no call to the IAudioClient3 period methods, which explains the 10 ms observation.
- Best fit for IAudioClient3: a "coexists with other apps" mode at 128 frames on onboard audio. Below that, use exclusive or KS.
- Query periods at run time for each endpoint, format and RAW setting. Never hard-code 128 or 48.

### Gaps
- No primary source gives the minimum shared period for the current `usbaudio2.sys` or for Realtek, Intel or AMD vendor drivers. Claims of a 10 ms floor for them are unverified.
- No documented Windows 11-specific change to IAudioClient3 limits was found.

## 4. Thread scheduling, timers, power and DPC latency

### Takeaway
Use an event-driven thread registered with MMCSS as "Pro Audio" at CRITICAL priority. That also gives the thread the "Deadline" quality-of-service level. Timer resolution only matters for polled designs, where a high-resolution waitable timer is the right tool. Long DPCs from other drivers cannot be fixed from user mode.

### Cited Findings
- `AvSetMmThreadCharacteristicsW(L"Pro Audio", &idx)` with `idx = 0` on first use; errors are ERROR_INVALID_TASK_NAME, ERROR_INVALID_TASK_INDEX and ERROR_PRIVILEGE_NOT_HELD. Undo with `AvRevertMmThreadCharacteristics`. — [Microsoft Learn: nf-avrt-avsetmmthreadcharacteristicsw](https://learn.microsoft.com/en-us/windows/win32/api/avrt/nf-avrt-avsetmmthreadcharacteristicsw)
- MMCSS "High" category, designed for Pro Audio, runs threads at priority 23-26. A thread that uses up its CPU quota drops to priority 1-7. — [Microsoft Learn: multimedia-class-scheduler-service](https://learn.microsoft.com/en-us/windows/win32/procthread/multimedia-class-scheduler-service)
- `SystemResponsiveness` reserves a percentage of CPU for low-priority work. Values below 10 or above 100 are clamped to 20, and 100 disables MMCSS. — [Microsoft Learn: multimedia-class-scheduler-service](https://learn.microsoft.com/en-us/windows/win32/procthread/multimedia-class-scheduler-service)
- Microsoft's new ASIO DLL also uses "Pro Audio" plus `AvSetMmThreadPriority`. — [MS low-latency-audio, USBAsio.cpp#L2020-L2022](https://github.com/microsoft/low-latency-audio/blob/5bba76b379a57a0673b2484aff3197d3d63c63ba/src/uac2-asio/USBAsio.cpp#L2020-L2022)
- QoS levels: MMCSS tags audio threads "Deadline" (high performance to meet deadlines). "Low" and "Eco" threads are steered to efficient cores. Processes that are playing audio are treated as High QoS. QoS can restrict or bias core choice on hybrid CPUs. — [Microsoft Learn: quality-of-service](https://learn.microsoft.com/en-us/windows/win32/procthread/quality-of-service)
- Work queues: `RtwqStartup`, `RtwqLockSharedWorkQueue(L"Audio", ...)`, `RtwqCreateAsyncResult`, then `RtwqPutWaitingWorkItem(event, ...)`, re-armed on each callback. Microsoft recommends this over private threads. — [Microsoft Learn: low-latency-audio](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/low-latency-audio)

**Timers and throttling**
- Since Windows 10 2004, `timeBeginPeriod` no longer changes resolution globally. On Windows 11, a window-owning process that is minimised, hidden or inaudible may lose its higher resolution. — [Microsoft Learn: nf-timeapi-timebeginperiod](https://learn.microsoft.com/en-us/windows/win32/api/timeapi/nf-timeapi-timebeginperiod)
- To keep it, call `SetProcessInformation(ProcessPowerThrottling)` with `ControlMask = PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION` and `StateMask = 0`. Use the EXECUTION_SPEED bit the same way to opt out of EcoQoS. — [Microsoft Learn: nf-processthreadsapi-setprocessinformation](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-setprocessinformation)
- `CreateWaitableTimerExW` with CREATE_WAITABLE_TIMER_HIGH_RESOLUTION (0x2) exists since Windows 10 1803. — [Microsoft Learn: nf-synchapi-createwaitabletimerexw](https://learn.microsoft.com/en-us/windows/win32/api/synchapi/nf-synchapi-createwaitabletimerexw)

**Affinity and DPCs**
- `SetThreadSelectedCpuSets` overrides the process default CPU sets for a thread. — [Microsoft Learn: nf-processthreadsapi-setthreadselectedcpusets](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-setthreadselectedcpusets)
- Microsoft's guideline is that a DPC should run no longer than 100 microseconds. While it runs, no thread can run on that processor. — [Microsoft Learn: guidelines-for-writing-dpc-routines](https://learn.microsoft.com/en-us/windows-hardware/drivers/kernel/guidelines-for-writing-dpc-routines)
- Reserved real-time cores with priorities 16-31 are documented for Windows IoT Enterprise. — [Windows IoT docs](https://learn.microsoft.com/en-us/windows/iot/iot-enterprise/soft-real-time/soft-real-time-application)

### Inferences
- Microsoft's sample comments use "ProAudio" while the registry task is "Pro Audio". Use the registry spelling and check for ERROR_INVALID_TASK_NAME.
- PortAudio's polled mode uses an ordinary waitable timer and raises resolution only if MMCSS fails, so its polling can be coarse. Use the high-resolution timer flag instead.
- An ASIO driver is a DLL inside a host process. Process-wide calls (power throttling, priority class) change the host, so prefer per-thread settings.
- Leave affinity unset by default. If offering an option, pick performance cores from `GetSystemCpuSetInformation` (highest EfficiencyClass) and use CPU sets, not hard affinity.
- One DPC at the 100 microsecond guideline is 10% of a 1 ms (48-frame) period but under 4% of 128 frames. Expect some machines to fail at 48 frames whatever the audio code does.
- Keep the callback free of locks, allocation, file I/O and page faults; pre-touch or `VirtualLock` buffers.

### Gaps
- No Microsoft guidance on core parking for audio was found. Advice to disable parking or C-states is anecdotal.
- No authoritative figures for wake-up latency from `KeSetEvent` to an MMCSS thread on current hardware were found. This needs measuring.

## 5. Device loss, preemption and notifications

### Takeaway
Treat every stream as disposable: on DEVICE_INVALIDATED or RESOURCES_INVALIDATED, release everything and rebuild on a non-real-time thread. KS has no such error channel, so it needs a timeout watchdog.

### Cited Findings
- AUDCLNT_E_DEVICE_INVALIDATED means the device was unplugged, reconfigured, disabled or removed. Recovery: release `IAudioClient` and all related interfaces, then re-activate the same device or the current default. — [Microsoft Learn: recovering-from-an-invalid-device-error](https://learn.microsoft.com/en-us/windows/win32/coreaudio/recovering-from-an-invalid-device-error)
- `IAudioSessionEvents::OnSessionDisconnected` gives the reason: device removal, audio service shutdown, format change, session logoff or disconnect, or exclusive-mode override. It arrives even when the stream is not running. — [Microsoft Learn: recovering-from-an-invalid-device-error](https://learn.microsoft.com/en-us/windows/win32/coreaudio/recovering-from-an-invalid-device-error)
- AUDCLNT_E_RESOURCES_INVALIDATED covers suspended streams, disconnected exclusive or offload streams, and packaged apps being quiesced. — [Microsoft Learn: nf-audioclient-iaudioclient-initialize](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient-initialize)
- Preemption: with it enabled, an exclusive request takes the device from shared clients. An existing exclusive client is never displaced. Both settings are per-device user options; the documented (Vista-era) default is exclusive allowed and preemption on. — [Microsoft Learn: exclusive-mode-streams](https://learn.microsoft.com/en-us/windows/win32/coreaudio/exclusive-mode-streams)
- `IMMNotificationClient` (via `RegisterEndpointNotificationCallback`) reports added, removed, state, default and property changes for all endpoints, so filter by ID. — [Microsoft Learn: device-events](https://learn.microsoft.com/en-us/windows/win32/coreaudio/device-events)
- Callback rules: never block, never register or unregister inside a callback, never release the last reference to an MMDevice object there. — [Microsoft Learn: nn-mmdeviceapi-immnotificationclient](https://learn.microsoft.com/en-us/windows/win32/api/mmdeviceapi/nn-mmdeviceapi-immnotificationclient)
- In PortAudio's KS path a device that stops signalling is detected only by timeout. — [PortAudio, pa_win_wdmks.c#L5908-L6180](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L5908-L6180)

### Inferences
- For ASIO: set a flag in the notification callback, let a control thread tear down, then send the host `kAsioResetRequest`.
- For KS, also register for device-interface removal (`CM_Register_Notification` on `KSCATEGORY_AUDIO`) and stop touching the mapped buffer before closing the pin. Any pointer into the buffer or position register is invalid after `CloseHandle`.
- To make KS usable alongside Windows sounds, ask users to set another default device or disable the endpoint in Windows. `KSPROPERTY_PIN_CINSTANCES` shows whether an instance is free.

### Gaps
- What the audio engine does when a KS client already holds the only pin instance is not documented in the sources read.

## 6. Is a custom kernel-mode driver faster than user-mode KS?

### Takeaway
For existing PCIe/HD Audio devices whose WaveRT driver already accepts a small buffer, no meaningful gain is expected, because the data path is already shared memory plus an event. For USB interfaces a dedicated driver can be faster because it controls USB transfer size and timing, which is what vendors do. Microsoft is building exactly that as open source. Signing cost and policy make a private kernel driver a poor first step.

### Cited Findings

**Evidence on speed**
- Microsoft built its audio class extension on KMDF, not user-mode UMDF, "to avoid any latency associated with task-switching multiple times from User to Kernel mode while streaming". — [Microsoft Learn: acx-audio-class-extensions-overview](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/acx-audio-class-extensions-overview)
- Microsoft, Yamaha and Qualcomm are developing a USB Audio Class 2 driver plus ASIO DLL, MIT licensed. The README on 24 December 2026 still says there is no public release. — [MS low-latency-audio, README.md](https://github.com/microsoft/low-latency-audio/blob/5bba76b379a57a0673b2484aff3197d3d63c63ba/README.md)
- In June 2026 Microsoft's Pete Brown said an optional preview would come "this fall" and would eventually be in-box. — [KVR, Pete Brown posts](https://www.kvraudio.com/forum/viewtopic.php?p=9257066)
- That driver accepts ASIO periods of 8 to 8192 frames; the default is 512. — [MS low-latency-audio, UAC_User.h#L34-L61](https://github.com/microsoft/low-latency-audio/blob/5bba76b379a57a0673b2484aff3197d3d63c63ba/src/shared/UAC_User.h#L34-L61)
- It locks the ASIO client's own buffers and maps them into the kernel, then signals a user event. The ASIO buffers bypass the Windows audio engine and the WaveRT buffer. — [MS low-latency-audio, AsioBufferObject.cpp#L123-L143](https://github.com/microsoft/low-latency-audio/blob/5bba76b379a57a0673b2484aff3197d3d63c63ba/src/uac2-driver/AsioBufferObject.cpp#L123-L143); [MS low-latency-audio, AsioBufferObject.cpp#L975](https://github.com/microsoft/low-latency-audio/blob/5bba76b379a57a0673b2484aff3197d3d63c63ba/src/uac2-driver/AsioBufferObject.cpp#L975)
- It runs a kernel mixing thread at HIGH_PRIORITY woken every 100 microseconds by a kernel timer with a 10 microsecond wake tolerance. — [MS low-latency-audio, AudioIsochronousEngine.cpp#L1092](https://github.com/microsoft/low-latency-audio/blob/5bba76b379a57a0673b2484aff3197d3d63c63ba/src/uac2-driver/AudioIsochronousEngine.cpp#L1092); [MS low-latency-audio, MixingEngineThread.cpp#L150-L175](https://github.com/microsoft/low-latency-audio/blob/5bba76b379a57a0673b2484aff3197d3d63c63ba/src/uac2-driver/MixingEngineThread.cpp#L150-L175)
- USB transfer length still adds delay: its table uses 4 ms per request for 512 frames and above, falling to 1 ms on high-speed devices at 48 frames and below. — [MS low-latency-audio, AudioIsochronousEngine.cpp#L52-L74](https://github.com/microsoft/low-latency-audio/blob/5bba76b379a57a0673b2484aff3197d3d63c63ba/src/uac2-driver/AudioIsochronousEngine.cpp#L52-L74)
- Its reported input latency is `period + (ms per request + offset)`; output is `period + offset`, plus a configurable constant. — [MS low-latency-audio, USBAsio.cpp#L1450-L1512](https://github.com/microsoft/low-latency-audio/blob/5bba76b379a57a0673b2484aff3197d3d63c63ba/src/uac2-asio/USBAsio.cpp#L1450-L1512)

**Signing and policy**
- Since Windows 10 1607, new kernel drivers must be signed by the Microsoft portal. An EV certificate is needed for a portal account. Production drivers should submit HLK results. — [Microsoft Learn: kernel-mode-code-signing-policy--windows-vista-and-later-](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/kernel-mode-code-signing-policy--windows-vista-and-later-)
- Attestation signing skips HLK, needs an EV certificate, and Microsoft now describes it as for testing purposes only. It cannot be published to retail users through Windows Update. The same page's table still shows attestation-signed drivers as accepted on Windows 10. — [Microsoft Learn: driver-signing-offerings](https://learn.microsoft.com/en-us/windows-hardware/drivers/dashboard/driver-signing-offerings); [Microsoft Learn: code-signing-attestation](https://learn.microsoft.com/en-us/windows-hardware/drivers/dashboard/code-signing-attestation)
- **2026 change:** the April 2026 update removed default trust for cross-signed drivers on Windows 11 24H2, 25H2, 26H1 and Server 2025. It starts in evaluation mode and enforces after 250 hours of use and 3 restarts (2 on Server) without a violation. The 250 hours replaced 100 hours in June 2026. An allow list exempts some well-known drivers. — [Microsoft Tech Community](https://techcommunity.microsoft.com/blog/windows-itpro-blog/advancing-windows-driver-security-removing-trust-for-the-cross-signed-driver-pro/4504818)
- Microsoft Support adds a 30-calendar-day minimum. CodeIntegrity event 3076 is audit, 3077 is block. — [Microsoft Support](https://support.microsoft.com/windows/the-windows-driver-policy-ecd2a78c-750c-415d-93f2-e37302ce0443)
- Organisations can trust their own signers with an App Control policy signed by an authority in the machine's Secure Boot PK or KEK. — [Microsoft Tech Community](https://techcommunity.microsoft.com/blog/windows-itpro-blog/advancing-windows-driver-security-removing-trust-for-the-cross-signed-driver-pro/4504818)
- **Attestation outlook, second-hand:** a repost of a Hardware Dev Center announcement says production drivers should use WHCP, that from H2 2027 attestation will not be enabled by default for new accounts, that non-PnP software drivers move to WHCP by H1 2028, that already signed drivers stay valid, and that client blocking behaviour is still to be announced. Seen only through search summaries; the page returned 403. — [ElevenForum repost](https://www.elevenforum.com/t/driver-certification-requirements-are-changing-attestation-signing-for-testing-whcp-for-production.51702/)
- Memory integrity (HVCI) is on by default on clean Windows 11 installs on compatible hardware. Drivers need non-executable pool, no writable-and-executable sections, no dynamic code, and 0x1000 section alignment. The HLK HVCI test must pass for Microsoft signing. — [Microsoft Learn: driver-compatibility-with-device-guard](https://learn.microsoft.com/en-us/windows-hardware/test/hlk/testref/driver-compatibility-with-device-guard)

**Rust in the kernel**
- windows-drivers-rs says it is "still in early stages of development and is not yet recommended for production use". It targets WDM, KMDF and UMDF; the crates.io build supports only KMDF 1.33. Crates at the revision read: wdk-sys 0.5.2, wdk 0.5.0, wdk-build 0.6.0, cargo-wdk 0.2.0. — [windows-drivers-rs](https://github.com/microsoft/windows-drivers-rs)
- Its header subsets are Base, Wdf, Gpio, Hid, ParallelPorts, Spb, Storage and Usb. There is no audio subset, and a search of the crates found no reference to portcls, ksmedia or ACX. — [windows-drivers-rs, ApiSubset](https://github.com/microsoft/windows-drivers-rs/blob/main/crates/wdk-build/src/lib.rs#L320)

### Inferences
- **In principle:** a kernel driver can process at DPC level or on a kernel thread and avoid waiting for a user thread. But the ASIO host's callback runs in user mode anyway, so one kernel-to-user wake per buffer remains in every design.
- **In practice, PCIe/HD Audio:** user-mode KS already writes the DMA buffer directly. A new kernel driver helps only if the existing driver refuses small buffers or has a slow notification path.
- **In practice, USB:** the inbox class driver owns transfer sizing, so user-mode KS cannot reduce it. Options are a vendor driver, Microsoft's new driver when released, or your own.
- A generic kernel driver "in front of" another vendor's KS driver adds a layer and removes nothing.
- The Microsoft driver source is the best reference design if a kernel path is ever needed. ASIO SDK licensing is separate from its MIT licence.
- Writing the kernel part in Rust would mean generating and maintaining your own PortCls (C++ COM-style) or ACX bindings. C++ is the lower-risk choice there. User-mode Rust is well supported.

**Suggested path order**

| Path | Smallest buffer to expect | Shares device | Effort | Use |
|---|---|---|---|---|
| IAudioClient3 | Driver minimum; 128 frames on inbox HDAudio | Yes | Low | Coexistence mode |
| WASAPI exclusive event | `GetDevicePeriod` minimum, about 3 ms in examples | No | Low to medium | Default |
| WaveRT KS | Whatever the driver accepts; probe downward | No | High | Opt-in lowest latency |
| Custom USB kernel driver | 8 frames accepted in Microsoft's source; stability unproven | Design choice | Very high, plus WHCP | Only for USB hardware you support |

### Gaps
- No published round-trip measurements of Microsoft's new driver were found, and no confirmation that the autumn 2026 preview shipped.
- No published example of a production Rust audio kernel driver was found.
- The original Microsoft post on attestation timelines should be read before any signing decision.
