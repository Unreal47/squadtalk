use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use protocol::{FRAME_SAMPLES, SAMPLE_RATE};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScreenAudioSource {
    pub pid: u32,
    pub exe_name: String,
    pub title: String,
    pub has_audio: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenAudioCaptureMode {
    None,
    SystemExcludeSelf,
    Process(u32),
}

impl ScreenAudioCaptureMode {
    pub fn from_parts(mode: &str, target_pid: Option<u32>) -> Self {
        match mode {
            "app" => match target_pid {
                Some(pid) if pid > 0 => Self::Process(pid),
                _ => Self::SystemExcludeSelf,
            },
            "system" | "system_no_self" => Self::SystemExcludeSelf,
            _ => Self::None,
        }
    }

    pub fn captures_audio(&self) -> bool {
        !matches!(self, Self::None)
    }
}

pub struct ScreenAudioCapturer {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
    pub rx: rtrb::Consumer<f32>,
}

impl Drop for ScreenAudioCapturer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl ScreenAudioCapturer {
    pub fn start(mode: ScreenAudioCaptureMode) -> Result<Option<Self>, String> {
        if !mode.captures_audio() {
            return Ok(None);
        }
        #[cfg(windows)]
        {
            win::start_process_loopback(mode).map(Some)
        }
        #[cfg(not(windows))]
        {
            let _ = mode;
            Err("Application audio capture is currently supported on Windows only.".into())
        }
    }
}

pub fn list_screen_audio_sources() -> Vec<ScreenAudioSource> {
    #[cfg(windows)]
    {
        win::list_sources()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[cfg(windows)]
pub(crate) mod win {
    use super::*;
    use std::collections::{HashMap, HashSet};
    use std::ffi::OsString;
    use std::mem::{size_of, ManuallyDrop};
    use std::os::windows::ffi::OsStringExt;
    use std::sync::mpsc;

    use windows::core::{implement, Interface, BOOL, HRESULT, PWSTR};
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0};
    use windows::Win32::Media::Audio::{
        eConsole, eRender, ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
        IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl,
        IAudioCaptureClient, IAudioClient, IAudioSessionControl2, IAudioSessionManager2,
        IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT,
        AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIOCLIENT_ACTIVATION_PARAMS,
        AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
        PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
        WAVEFORMATEX, WAVE_FORMAT_PCM,
    };
    use windows::Win32::System::Com::StructuredStorage::{
        PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, IAgileObject, IAgileObject_Impl, BLOB,
        CLSCTX_ALL, COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Threading::{
        CreateEventW, GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, SetEvent,
        WaitForSingleObject, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::System::Variant::VT_BLOB;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowLongW, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, IsWindowVisible, GWL_EXSTYLE, WS_EX_TOOLWINDOW,
    };

    struct ComGuard;
    impl Drop for ComGuard {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    pub(crate) fn query_exe_name(pid: u32) -> Option<String> {
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_FORMAT(0),
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            );
            let _ = CloseHandle(handle);
            ok.ok()?;
            let path = OsString::from_wide(&buf[..len as usize])
                .to_string_lossy()
                .to_string();
            let file = std::path::Path::new(&path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&path)
                .to_string();
            if file.is_empty() {
                None
            } else {
                Some(file)
            }
        }
    }

    pub(crate) fn active_audio_pids() -> HashSet<u32> {
        let mut pids = HashSet::new();
        unsafe {
            let com_hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            let _guard = com_hr.is_ok().then_some(ComGuard);

            let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            else {
                return pids;
            };
            let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
                return pids;
            };
            let Ok(mgr) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                return pids;
            };
            let Ok(sessions) = mgr.GetSessionEnumerator() else {
                return pids;
            };
            let count = sessions.GetCount().unwrap_or(0);
            for i in 0..count {
                if let Ok(ctrl) = sessions.GetSession(i) {
                    if let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() {
                        if let Ok(pid) = ctrl2.GetProcessId() {
                            if pid != 0 {
                                pids.insert(pid);
                            }
                        }
                    }
                }
            }
        }
        pids
    }

    pub fn list_sources() -> Vec<ScreenAudioSource> {
        let self_pid = unsafe { GetCurrentProcessId() };
        let audio_pids = active_audio_pids();
        let mut by_pid: HashMap<u32, ScreenAudioSource> = HashMap::new();

        struct EnumCtx<'a> {
            self_pid: u32,
            audio_pids: &'a HashSet<u32>,
            by_pid: &'a mut HashMap<u32, ScreenAudioSource>,
        }

        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = &mut *(lparam.0 as *mut EnumCtx<'_>);
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }
            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
                return BOOL(1);
            }
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                return BOOL(1);
            }
            let mut title_buf = vec![0u16; (len as usize) + 1];
            let copied = GetWindowTextW(hwnd, &mut title_buf);
            if copied <= 0 {
                return BOOL(1);
            }
            let title = String::from_utf16_lossy(&title_buf[..copied as usize])
                .trim()
                .to_string();
            if title.is_empty() {
                return BOOL(1);
            }
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 || pid == ctx.self_pid {
                return BOOL(1);
            }
            let Some(exe_name) = query_exe_name(pid) else {
                return BOOL(1);
            };
            let exe_lower = exe_name.to_ascii_lowercase();
            if matches!(
                exe_lower.as_str(),
                "squadtalk.exe"
                    | "applicationframehost.exe"
                    | "textinputhost.exe"
                    | "shellexperiencehost.exe"
            ) {
                return BOOL(1);
            }
            let has_audio = ctx.audio_pids.contains(&pid);
            ctx.by_pid.entry(pid).or_insert_with(|| ScreenAudioSource {
                pid,
                exe_name,
                title,
                has_audio,
            });
            BOOL(1)
        }

        let mut ctx = EnumCtx {
            self_pid,
            audio_pids: &audio_pids,
            by_pid: &mut by_pid,
        };
        unsafe {
            let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut _ as isize));
        }

        // Also surface active audio sessions whose process has no visible top-level window.
        for &pid in &audio_pids {
            if pid == 0 || pid == self_pid || by_pid.contains_key(&pid) {
                continue;
            }
            if let Some(exe_name) = query_exe_name(pid) {
                let exe_lower = exe_name.to_ascii_lowercase();
                if matches!(exe_lower.as_str(), "squadtalk.exe" | "msedgewebview2.exe") {
                    continue;
                }
                let stem = exe_name.trim_end_matches(".exe").to_string();
                by_pid.insert(
                    pid,
                    ScreenAudioSource {
                        pid,
                        exe_name,
                        title: stem,
                        has_audio: true,
                    },
                );
            }
        }

        let mut out: Vec<ScreenAudioSource> = by_pid.into_values().collect();
        out.sort_by(|a, b| {
            b.has_audio
                .cmp(&a.has_audio)
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });
        out
    }

    struct EventHandle(HANDLE);
    unsafe impl Send for EventHandle {}
    unsafe impl Sync for EventHandle {}
    impl Drop for EventHandle {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    #[implement(IActivateAudioInterfaceCompletionHandler, IAgileObject)]
    struct SharedActivationHandler {
        event: Arc<EventHandle>,
        slot: Arc<std::sync::Mutex<Option<windows::core::Result<IAudioClient>>>>,
    }

    impl IAgileObject_Impl for SharedActivationHandler_Impl {}

    impl IActivateAudioInterfaceCompletionHandler_Impl for SharedActivationHandler_Impl {
        fn ActivateCompleted(
            &self,
            activateoperation: windows::core::Ref<'_, IActivateAudioInterfaceAsyncOperation>,
        ) -> windows::core::Result<()> {
            let result = (|| {
                let op = activateoperation
                    .as_ref()
                    .ok_or_else(|| windows::core::Error::from(HRESULT(-2147467261)))?;
                let mut hr = HRESULT(0);
                let mut unk = None;
                unsafe { op.GetActivateResult(&mut hr, &mut unk)? };
                hr.ok()?;
                let unk = unk.ok_or_else(|| windows::core::Error::from(HRESULT(-2147467261)))?;
                unk.cast::<IAudioClient>()
            })();
            *self.slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
            unsafe {
                let _ = SetEvent(self.event.0);
            }
            Ok(())
        }
    }

    fn open_process_loopback_client(pid: u32, include_tree: bool) -> Result<IAudioClient, String> {
        unsafe {
            let raw_event = CreateEventW(None, false, false, None)
                .map_err(|e| format!("CreateEventW failed: {e}"))?;
            let event = Arc::new(EventHandle(raw_event));
            let slot = Arc::new(std::sync::Mutex::new(None));
            let handler: IActivateAudioInterfaceCompletionHandler = SharedActivationHandler {
                event: Arc::clone(&event),
                slot: Arc::clone(&slot),
            }
            .into();

            let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
                ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
                Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                    ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                        TargetProcessId: pid,
                        ProcessLoopbackMode: if include_tree {
                            PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE
                        } else {
                            PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE
                        },
                    },
                },
            };

            let prop_inner = PROPVARIANT_0_0 {
                vt: VT_BLOB,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                        pBlobData: (&mut params as *mut AUDIOCLIENT_ACTIVATION_PARAMS).cast(),
                    },
                },
            };
            let prop = ManuallyDrop::new(PROPVARIANT {
                Anonymous: PROPVARIANT_0 {
                    Anonymous: ManuallyDrop::new(prop_inner),
                },
            });

            let op = ActivateAudioInterfaceAsync(
                VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
                &IAudioClient::IID,
                Some(&*prop),
                &handler,
            )
            .map_err(|e| format!("ActivateAudioInterfaceAsync failed: {e}"))?;

            let wait = WaitForSingleObject(event.0, 5000);
            drop(op);
            if wait != WAIT_OBJECT_0 {
                return Err("Timed out waiting for WASAPI process loopback activation".into());
            }

            let res = slot
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
                .ok_or_else(|| "WASAPI activation handler did not produce a client".to_string())?;
            res.map_err(|e| format!("WASAPI process loopback error: {e}"))
        }
    }

    pub fn start_process_loopback(
        mode: ScreenAudioCaptureMode,
    ) -> Result<ScreenAudioCapturer, String> {
        let (target_pid, include_tree) = match mode {
            ScreenAudioCaptureMode::Process(pid) => (pid, true),
            ScreenAudioCaptureMode::SystemExcludeSelf => (unsafe { GetCurrentProcessId() }, false),
            ScreenAudioCaptureMode::None => return Err("Audio capture mode is None".into()),
        };

        let (mut tx, rx) = rtrb::RingBuffer::<f32>::new(FRAME_SAMPLES * 24);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);

        let join = std::thread::Builder::new()
            .name("squadtalk-screen-audio".into())
            .spawn(move || unsafe {
                let com_hr = CoInitializeEx(None, COINIT_MULTITHREADED);
                let _com = com_hr.is_ok().then_some(ComGuard);

                let client = match open_process_loopback_client(target_pid, include_tree) {
                    Ok(c) => c,
                    Err(err) => {
                        let _ = ready_tx.send(Err(err));
                        return;
                    }
                };

                let channels: u16 = 2;
                let bits_per_sample: u16 = 16;
                let block_align = channels * (bits_per_sample / 8);
                let format = WAVEFORMATEX {
                    wFormatTag: WAVE_FORMAT_PCM as u16,
                    nChannels: channels,
                    nSamplesPerSec: SAMPLE_RATE,
                    nAvgBytesPerSec: SAMPLE_RATE * block_align as u32,
                    nBlockAlign: block_align,
                    wBitsPerSample: bits_per_sample,
                    cbSize: 0,
                };

                // 200ms shared buffer (in 100-ns units)
                if let Err(err) = client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK,
                    2_000_000,
                    0,
                    &format,
                    None,
                ) {
                    let _ = ready_tx.send(Err(format!("IAudioClient::Initialize failed: {err}")));
                    return;
                }

                let capture: IAudioCaptureClient = match client.GetService() {
                    Ok(c) => c,
                    Err(err) => {
                        let _ = ready_tx.send(Err(format!(
                            "GetService(IAudioCaptureClient) failed: {err}"
                        )));
                        return;
                    }
                };

                if let Err(err) = client.Start() {
                    let _ = ready_tx.send(Err(format!("IAudioClient::Start failed: {err}")));
                    return;
                }

                let _ = ready_tx.send(Ok(()));

                while !stop_flag.load(Ordering::Relaxed) {
                    let mut packet_len = capture.GetNextPacketSize().unwrap_or(0);
                    if packet_len == 0 {
                        std::thread::sleep(std::time::Duration::from_millis(8));
                        continue;
                    }
                    while packet_len > 0 && !stop_flag.load(Ordering::Relaxed) {
                        let mut data_ptr: *mut u8 = std::ptr::null_mut();
                        let mut num_frames: u32 = 0;
                        let mut flags: u32 = 0;
                        if capture
                            .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                            .is_err()
                        {
                            break;
                        }
                        let frames = num_frames as usize;
                        if (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0
                            || data_ptr.is_null()
                        {
                            for _ in 0..frames {
                                let _ = tx.push(0.0);
                            }
                        } else {
                            let samples = std::slice::from_raw_parts(
                                data_ptr as *const i16,
                                frames * channels as usize,
                            );
                            for frame in samples.chunks_exact(channels as usize) {
                                let mono = (frame[0] as f32 + frame[1] as f32) / (2.0 * 32768.0);
                                let _ = tx.push(mono.clamp(-1.0, 1.0));
                            }
                        }
                        let _ = capture.ReleaseBuffer(num_frames);
                        packet_len = capture.GetNextPacketSize().unwrap_or(0);
                    }
                }

                let _ = client.Stop();
            })
            .map_err(|e| format!("Failed to spawn screen audio capture thread: {e}"))?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(ScreenAudioCapturer {
                stop,
                join: Some(join),
                rx,
            }),
            Ok(Err(err)) => {
                stop.store(true, Ordering::Relaxed);
                let _ = join.join();
                Err(err)
            }
            Err(_) => {
                stop.store(true, Ordering::Relaxed);
                let _ = join.join();
                Err("Screen audio capture thread terminated before initialization".into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn list_sources_works() {
        let sources = list_screen_audio_sources();
        eprintln!("listed {} sources", sources.len());
    }

    #[cfg(windows)]
    #[test]
    fn process_loopback_activates() {
        let cap = ScreenAudioCapturer::start(ScreenAudioCaptureMode::SystemExcludeSelf)
            .expect("process loopback exclude activation should succeed on Windows 10/11")
            .expect("capturer present");
        std::thread::sleep(std::time::Duration::from_millis(40));
        drop(cap);

        let cap_pid =
            ScreenAudioCapturer::start(ScreenAudioCaptureMode::Process(std::process::id()))
                .expect("process loopback include activation should succeed on Windows 10/11")
                .expect("capturer present");
        std::thread::sleep(std::time::Duration::from_millis(40));
        drop(cap_pid);
    }
}
