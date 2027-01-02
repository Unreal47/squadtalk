use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use protocol::{
    ScreenFrameHeader, MAX_SCREEN_FRAME_BYTES, SCREEN_CODEC_H264_DELTA, SCREEN_CODEC_H264_KEY,
    SCREEN_FRAME_HEADER_LEN,
};
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScreenCaptureSource {
    pub id: String,
    pub kind: String,
    pub handle: i64,
    pub pid: u32,
    pub exe_name: String,
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub has_audio: bool,
}

#[derive(Debug, Clone)]
pub struct NativeScreenConfig {
    pub share_id: u64,
    pub sender_id: u32,
    pub source_kind: String,
    pub source_handle: i64,
    pub max_width: u32,
    pub max_height: u32,
    pub fps: u32,
    pub bitrate_bps: u32,
}

pub struct ScreenVideoCapturer {
    share_id: u64,
    stop: Arc<AtomicBool>,
    force_keyframe: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Drop for ScreenVideoCapturer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl ScreenVideoCapturer {
    pub fn share_id(&self) -> u64 {
        self.share_id
    }

    pub fn force_keyframe(&self) {
        self.force_keyframe.store(true, Ordering::Relaxed);
    }

    pub fn start(
        cfg: NativeScreenConfig,
        video_tx: Arc<(std::sync::Mutex<VecDeque<Vec<u8>>>, Notify)>,
        err_tx: tokio::sync::mpsc::UnboundedSender<crate::ClientEvent>,
        ended_tx: Option<tokio::sync::mpsc::UnboundedSender<u64>>,
    ) -> Result<Self, String> {
        #[cfg(windows)]
        {
            win::start_native_capture(cfg, video_tx, err_tx, ended_tx)
        }
        #[cfg(not(windows))]
        {
            let _ = (cfg, video_tx, err_tx, ended_tx);
            Err("Native screen video capture is only supported on Windows.".into())
        }
    }
}

pub fn list_screen_capture_sources() -> Vec<ScreenCaptureSource> {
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
mod win {
    use super::*;
    use std::mem::{size_of, ManuallyDrop};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use windows::core::{Interface, BOOL};
    use windows::Graphics::Capture::{
        Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
    };
    use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
    use windows::Graphics::DirectX::DirectXPixelFormat;
    use windows::Graphics::SizeInt32;
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Direct3D::{
        D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
    };
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
        ID3D11VideoContext, ID3D11VideoDevice, ID3D11VideoProcessor,
        ID3D11VideoProcessorEnumerator, ID3D11VideoProcessorInputView,
        ID3D11VideoProcessorOutputView, D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ,
        D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
        D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
        D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
        D3D11_VIDEO_PROCESSOR_CONTENT_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC,
        D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC,
        D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_STREAM,
        D3D11_VIDEO_USAGE_PLAYBACK_NORMAL, D3D11_VPIV_DIMENSION_TEXTURE2D,
        D3D11_VPOV_DIMENSION_TEXTURE2D,
    };
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_FORMAT_NV12, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
    };
    use windows::Win32::Graphics::Dxgi::IDXGIDevice;
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
    };
    use windows::Win32::Media::MediaFoundation::{
        eAVEncH264VProfile_Main, CODECAPI_AVEncCommonMeanBitRate,
        CODECAPI_AVEncCommonRateControlMode, CODECAPI_AVEncMPVGOPSize,
        CODECAPI_AVEncVideoForceKeyFrame, CODECAPI_AVLowLatencyMode, ICodecAPI, IMFActivate,
        IMFMediaEventGenerator, IMFMediaType, IMFSample, IMFTransform, METransformHaveOutput,
        METransformNeedInput, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
        MFMediaType_Video, MFSampleExtension_CleanPoint, MFShutdown, MFStartup, MFTEnumEx,
        MFVideoFormat_H264, MFVideoFormat_NV12, MFVideoInterlace_Progressive,
        MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS, MFSTARTUP_NOSOCKET, MFT_CATEGORY_VIDEO_ENCODER,
        MFT_ENUM_FLAG_ASYNCMFT, MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER,
        MFT_ENUM_FLAG_SYNCMFT, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
        MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER,
        MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFT_REGISTER_TYPE_INFO, MF_EVENT_FLAG_NO_WAIT,
        MF_E_NO_EVENTS_AVAILABLE, MF_E_TRANSFORM_NEED_MORE_INPUT, MF_E_TRANSFORM_STREAM_CHANGE,
        MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
        MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO,
        MF_MT_SUBTYPE, MF_TRANSFORM_ASYNC, MF_TRANSFORM_ASYNC_UNLOCK, MF_VERSION,
    };
    const MONITORINFOF_PRIMARY: u32 = 1;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::System::WinRT::Direct3D11::{
        CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
    };
    use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
    use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowLongW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, GWL_EXSTYLE,
        WS_EX_TOOLWINDOW,
    };

    struct RoGuard;
    impl Drop for RoGuard {
        fn drop(&mut self) {
            unsafe { RoUninitialize() };
        }
    }

    struct MfGuard;
    impl Drop for MfGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = MFShutdown();
            }
        }
    }

    pub(crate) fn push_video_packet(
        slot: &(std::sync::Mutex<VecDeque<Vec<u8>>>, Notify),
        packet: Vec<u8>,
    ) {
        let is_delta = packet.get(25).copied() == Some(SCREEN_CODEC_H264_DELTA);
        let mut q = slot.0.lock().unwrap_or_else(|e| e.into_inner());
        if !is_delta {
            q.clear();
            q.push_back(packet);
            drop(q);
            slot.1.notify_one();
        } else if q.len() < 6 {
            q.push_back(packet);
            drop(q);
            slot.1.notify_one();
        }
    }
    #[inline]
    fn pack_u32_pair(hi: u32, lo: u32) -> u64 {
        ((hi as u64) << 32) | (lo as u64)
    }

    pub fn list_sources() -> Vec<ScreenCaptureSource> {
        let mut sources = Vec::new();

        // 1. Monitors
        struct MonCtx {
            idx: usize,
            out: Vec<ScreenCaptureSource>,
        }
        unsafe extern "system" fn enum_mon(
            hmon: HMONITOR,
            _hdc: HDC,
            _rc: *mut RECT,
            lparam: LPARAM,
        ) -> BOOL {
            let ctx = &mut *(lparam.0 as *mut MonCtx);
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(hmon, &mut info.monitorInfo).as_bool() {
                ctx.idx += 1;
                let r = info.monitorInfo.rcMonitor;
                let width = (r.right - r.left).max(1) as u32;
                let height = (r.bottom - r.top).max(1) as u32;
                let primary = (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0;
                let title = if primary {
                    format!("Monitor {} ({width}×{height}) ★", ctx.idx)
                } else {
                    format!("Monitor {} ({width}×{height})", ctx.idx)
                };
                ctx.out.push(ScreenCaptureSource {
                    id: format!("monitor:{}", hmon.0 as isize),
                    kind: "monitor".into(),
                    handle: hmon.0 as isize as i64,
                    pid: 0,
                    exe_name: String::new(),
                    title,
                    width,
                    height,
                    has_audio: false,
                });
            }
            BOOL(1)
        }
        let mut mctx = MonCtx {
            idx: 0,
            out: Vec::new(),
        };
        unsafe {
            let _ = EnumDisplayMonitors(
                None,
                None,
                Some(enum_mon),
                LPARAM(&mut mctx as *mut _ as isize),
            );
        }
        sources.extend(mctx.out);

        // 2. Visible windows (non-minimized, non-toolwindow, excluding SquadTalk)
        let self_pid = unsafe { GetCurrentProcessId() };
        let audio_pids = crate::screen_audio::win::active_audio_pids();

        struct WinCtx<'a> {
            self_pid: u32,
            audio_pids: &'a std::collections::HashSet<u32>,
            out: Vec<ScreenCaptureSource>,
        }
        unsafe extern "system" fn enum_win(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = &mut *(lparam.0 as *mut WinCtx<'_>);
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return BOOL(1);
            }
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if (ex & WS_EX_TOOLWINDOW.0) != 0 {
                return BOOL(1);
            }
            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect).is_err() {
                return BOOL(1);
            }
            let width = (rect.right - rect.left).max(0) as u32;
            let height = (rect.bottom - rect.top).max(0) as u32;
            if width < 120 || height < 80 {
                return BOOL(1);
            }
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                return BOOL(1);
            }
            let mut buf = vec![0u16; (len as usize) + 1];
            let copied = GetWindowTextW(hwnd, &mut buf);
            if copied <= 0 {
                return BOOL(1);
            }
            let title = String::from_utf16_lossy(&buf[..copied as usize])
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
            let Some(exe_name) = crate::screen_audio::win::query_exe_name(pid) else {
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
            ctx.out.push(ScreenCaptureSource {
                id: format!("window:{}", hwnd.0 as isize),
                kind: "window".into(),
                handle: hwnd.0 as isize as i64,
                pid,
                exe_name,
                title,
                width,
                height,
                has_audio,
            });
            BOOL(1)
        }
        let mut wctx = WinCtx {
            self_pid,
            audio_pids: &audio_pids,
            out: Vec::new(),
        };
        unsafe {
            let _ = EnumWindows(Some(enum_win), LPARAM(&mut wctx as *mut _ as isize));
        }
        wctx.out.sort_by(|a, b| {
            b.has_audio
                .cmp(&a.has_audio)
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });
        sources.extend(wctx.out);
        sources
    }

    pub(crate) fn fit_even_dimensions(
        src_w: u32,
        src_h: u32,
        max_w: u32,
        max_h: u32,
    ) -> (u32, u32) {
        let sw = src_w.max(64) as f64;
        let sh = src_h.max(64) as f64;
        let scale = (max_w.max(64) as f64 / sw)
            .min(max_h.max(64) as f64 / sh)
            .min(1.0);
        let w = (((sw * scale).round() as u32).max(64)) & !1;
        let h = (((sh * scale).round() as u32).max(64)) & !1;
        (w.max(64), h.max(64))
    }

    struct GpuScaler {
        video_device: ID3D11VideoDevice,
        video_context: ID3D11VideoContext,
        enumerator: ID3D11VideoProcessorEnumerator,
        processor: ID3D11VideoProcessor,
        nv12_tex: ID3D11Texture2D,
        nv12_out_view: ID3D11VideoProcessorOutputView,
        nv12_staging: ID3D11Texture2D,
        src_w: u32,
        src_h: u32,
        dst_w: u32,
        dst_h: u32,
    }

    impl GpuScaler {
        fn new(
            device: &ID3D11Device,
            src_w: u32,
            src_h: u32,
            dst_w: u32,
            dst_h: u32,
        ) -> Result<Self, String> {
            unsafe {
                let video_device: ID3D11VideoDevice = device
                    .cast()
                    .map_err(|e| format!("ID3D11VideoDevice unavailable: {e}"))?;
                let ctx = device
                    .GetImmediateContext()
                    .map_err(|e| format!("GetImmediateContext failed: {e}"))?;
                let video_context: ID3D11VideoContext = ctx
                    .cast()
                    .map_err(|e| format!("ID3D11VideoContext unavailable: {e}"))?;

                let content_desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                    InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                    InputFrameRate: DXGI_RATIONAL {
                        Numerator: 60,
                        Denominator: 1,
                    },
                    InputWidth: src_w,
                    InputHeight: src_h,
                    OutputFrameRate: DXGI_RATIONAL {
                        Numerator: 60,
                        Denominator: 1,
                    },
                    OutputWidth: dst_w,
                    OutputHeight: dst_h,
                    Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
                };
                let enumerator = video_device
                    .CreateVideoProcessorEnumerator(&content_desc)
                    .map_err(|e| format!("CreateVideoProcessorEnumerator failed: {e}"))?;
                let processor = video_device
                    .CreateVideoProcessor(&enumerator, 0)
                    .map_err(|e| format!("CreateVideoProcessor failed: {e}"))?;

                let nv12_desc = D3D11_TEXTURE2D_DESC {
                    Width: dst_w,
                    Height: dst_h,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_NV12,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                    CPUAccessFlags: 0,
                    MiscFlags: 0,
                };
                let mut nv12_tex = None;
                device
                    .CreateTexture2D(&nv12_desc, None, Some(&mut nv12_tex))
                    .map_err(|e| format!("CreateTexture2D NV12 failed: {e}"))?;
                let nv12_tex = nv12_tex.unwrap();

                let out_view_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                    ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                        Texture2D: Default::default(),
                    },
                };
                let mut nv12_out_view = None;
                video_device
                    .CreateVideoProcessorOutputView(
                        &nv12_tex,
                        &enumerator,
                        &out_view_desc,
                        Some(&mut nv12_out_view),
                    )
                    .map_err(|e| format!("CreateVideoProcessorOutputView failed: {e}"))?;
                let nv12_out_view = nv12_out_view.unwrap();

                let staging_desc = D3D11_TEXTURE2D_DESC {
                    Width: dst_w,
                    Height: dst_h,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_NV12,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    MiscFlags: 0,
                };
                let mut nv12_staging = None;
                device
                    .CreateTexture2D(&staging_desc, None, Some(&mut nv12_staging))
                    .map_err(|e| format!("CreateTexture2D staging NV12 failed: {e}"))?;
                let nv12_staging = nv12_staging.unwrap();

                Ok(Self {
                    video_device,
                    video_context,
                    enumerator,
                    processor,
                    nv12_tex,
                    nv12_out_view,
                    nv12_staging,
                    src_w,
                    src_h,
                    dst_w,
                    dst_h,
                })
            }
        }

        fn convert_to_nv12(
            &self,
            ctx: &ID3D11DeviceContext,
            src_tex: &ID3D11Texture2D,
            dst_buf: &mut [u8],
        ) -> Result<(), String> {
            unsafe {
                let in_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                    FourCC: 0,
                    ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                        Texture2D: Default::default(),
                    },
                };
                let mut in_view: Option<ID3D11VideoProcessorInputView> = None;
                self.video_device
                    .CreateVideoProcessorInputView(
                        src_tex,
                        &self.enumerator,
                        &in_desc,
                        Some(&mut in_view),
                    )
                    .map_err(|e| format!("CreateVideoProcessorInputView failed: {e}"))?;

                let mut streams = [D3D11_VIDEO_PROCESSOR_STREAM {
                    Enable: BOOL(1),
                    pInputSurface: ManuallyDrop::new(in_view),
                    ..Default::default()
                }];
                let res = self.video_context.VideoProcessorBlt(
                    &self.processor,
                    &self.nv12_out_view,
                    0,
                    &streams,
                );
                ManuallyDrop::drop(&mut streams[0].pInputSurface);
                res.map_err(|e| format!("VideoProcessorBlt failed: {e}"))?;

                ctx.CopyResource(&self.nv12_staging, &self.nv12_tex);

                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                ctx.Map(&self.nv12_staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                    .map_err(|e| format!("D3D11 Map NV12 failed: {e}"))?;

                let pitch = mapped.RowPitch as usize;
                let w = self.dst_w as usize;
                let h = self.dst_h as usize;
                let src_ptr = mapped.pData as *const u8;
                // Copy Y plane (h rows) + interleaved UV plane (h/2 rows)
                let total_rows = h + h / 2;
                for row in 0..total_rows {
                    let s = std::slice::from_raw_parts(src_ptr.add(row * pitch), w);
                    dst_buf[row * w..(row + 1) * w].copy_from_slice(s);
                }

                ctx.Unmap(&self.nv12_staging, 0);
                Ok(())
            }
        }
    }

    pub(crate) struct H264Encoder {
        transform: IMFTransform,
        event_gen: Option<IMFMediaEventGenerator>,
        need_input_ready: usize,
        provides_output_samples: bool,
        output_buf_size: u32,
        width: u32,
        height: u32,
        fps: u32,
        cached_sps: Option<Vec<u8>>,
        cached_pps: Option<Vec<u8>>,
        frame_index: u64,
    }

    impl H264Encoder {
        pub(crate) fn new(
            width: u32,
            height: u32,
            fps: u32,
            bitrate_bps: u32,
        ) -> Result<Self, String> {
            unsafe {
                let out_info = MFT_REGISTER_TYPE_INFO {
                    guidMajorType: MFMediaType_Video,
                    guidSubtype: MFVideoFormat_H264,
                };
                // Try hardware MFTs first, then synchronous software MS H.264 MFT.
                let flag_sets = [
                    MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
                    MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER,
                ];

                let mut last_err = String::from("No Media Foundation H.264 encoder available");
                for flags in flag_sets {
                    let mut activates_ptr: *mut Option<IMFActivate> = std::ptr::null_mut();
                    let mut count: u32 = 0;
                    if MFTEnumEx(
                        MFT_CATEGORY_VIDEO_ENCODER,
                        flags,
                        None,
                        Some(&out_info),
                        &mut activates_ptr,
                        &mut count,
                    )
                    .is_err()
                        || count == 0
                        || activates_ptr.is_null()
                    {
                        continue;
                    }
                    let activates = std::slice::from_raw_parts_mut(activates_ptr, count as usize);
                    for act_opt in activates.iter_mut() {
                        if let Some(act) = act_opt.take() {
                            match Self::try_init_activate(&act, width, height, fps, bitrate_bps) {
                                Ok(enc) => {
                                    for rest in activates.iter_mut() {
                                        drop(rest.take());
                                    }
                                    CoTaskMemFree(Some(activates_ptr.cast()));
                                    return Ok(enc);
                                }
                                Err(err) => {
                                    last_err = err;
                                    let _ = act.ShutdownObject();
                                }
                            }
                        }
                    }
                    CoTaskMemFree(Some(activates_ptr.cast()));
                }
                Err(last_err)
            }
        }

        unsafe fn try_init_activate(
            activate: &IMFActivate,
            width: u32,
            height: u32,
            fps: u32,
            bitrate_bps: u32,
        ) -> Result<Self, String> {
            let transform: IMFTransform = activate
                .ActivateObject()
                .map_err(|e| format!("ActivateObject failed: {e}"))?;

            let mut event_gen = None;
            if let Ok(attrs) = transform.GetAttributes() {
                if attrs.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0 {
                    attrs
                        .SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)
                        .map_err(|e| format!("MF_TRANSFORM_ASYNC_UNLOCK failed: {e}"))?;
                    event_gen = Some(
                        transform
                            .cast::<IMFMediaEventGenerator>()
                            .map_err(|e| format!("IMFMediaEventGenerator cast failed: {e}"))?,
                    );
                }
            }

            // Configure low latency + CBR bitrate + GOP before setting types
            if let Ok(codec_api) = transform.cast::<ICodecAPI>() {
                let low_lat = VARIANT::from(true);
                let _ = codec_api.SetValue(&CODECAPI_AVLowLatencyMode, &low_lat);
                let rc_cbr = VARIANT::from(0u32);
                let _ = codec_api.SetValue(&CODECAPI_AVEncCommonRateControlMode, &rc_cbr);
                let br = VARIANT::from(bitrate_bps);
                let _ = codec_api.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &br);
                let gop = VARIANT::from((fps * 2).max(15));
                let _ = codec_api.SetValue(&CODECAPI_AVEncMPVGOPSize, &gop);
            }

            let out_type: IMFMediaType =
                MFCreateMediaType().map_err(|e| format!("MFCreateMediaType out failed: {e}"))?;
            out_type
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|e| e.to_string())?;
            out_type
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
                .map_err(|e| e.to_string())?;
            out_type
                .SetUINT32(&MF_MT_AVG_BITRATE, bitrate_bps)
                .map_err(|e| e.to_string())?;
            out_type
                .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .map_err(|e| e.to_string())?;
            out_type
                .SetUINT64(&MF_MT_FRAME_SIZE, pack_u32_pair(width, height))
                .map_err(|e| e.to_string())?;
            out_type
                .SetUINT64(&MF_MT_FRAME_RATE, pack_u32_pair(fps, 1))
                .map_err(|e| e.to_string())?;
            out_type
                .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u32_pair(1, 1))
                .map_err(|e| e.to_string())?;
            let _ = out_type.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Main.0 as u32);
            transform
                .SetOutputType(0, &out_type, 0)
                .map_err(|e| format!("SetOutputType(H264) failed: {e}"))?;

            let in_type: IMFMediaType =
                MFCreateMediaType().map_err(|e| format!("MFCreateMediaType in failed: {e}"))?;
            in_type
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|e| e.to_string())?;
            in_type
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)
                .map_err(|e| e.to_string())?;
            in_type
                .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .map_err(|e| e.to_string())?;
            in_type
                .SetUINT64(&MF_MT_FRAME_SIZE, pack_u32_pair(width, height))
                .map_err(|e| e.to_string())?;
            in_type
                .SetUINT64(&MF_MT_FRAME_RATE, pack_u32_pair(fps, 1))
                .map_err(|e| e.to_string())?;
            in_type
                .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u32_pair(1, 1))
                .map_err(|e| e.to_string())?;
            let _ = in_type.SetUINT32(&MF_MT_DEFAULT_STRIDE, width);
            transform
                .SetInputType(0, &in_type, 0)
                .map_err(|e| format!("SetInputType(NV12) failed: {e}"))?;

            let out_stream_info = transform
                .GetOutputStreamInfo(0)
                .map_err(|e| format!("GetOutputStreamInfo failed: {e}"))?;
            let provides_output_samples =
                (out_stream_info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32) != 0;
            let output_buf_size = out_stream_info.cbSize.max(1024 * 1024);

            transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)
                .map_err(|e| format!("BEGIN_STREAMING failed: {e}"))?;
            transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)
                .map_err(|e| format!("START_OF_STREAM failed: {e}"))?;

            Ok(Self {
                transform,
                event_gen,
                need_input_ready: 0,
                provides_output_samples,
                output_buf_size,
                width,
                height,
                fps,
                cached_sps: None,
                cached_pps: None,
                frame_index: 0,
            })
        }

        pub(crate) fn encode_nv12(
            &mut self,
            nv12: &[u8],
            force_keyframe: bool,
        ) -> Result<Vec<(bool, Vec<u8>)>, String> {
            unsafe {
                if force_keyframe {
                    if let Ok(codec_api) = self.transform.cast::<ICodecAPI>() {
                        let v = VARIANT::from(1u32);
                        let _ = codec_api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &v);
                    }
                }

                let sample: IMFSample =
                    MFCreateSample().map_err(|e| format!("MFCreateSample failed: {e}"))?;
                let buffer = MFCreateMemoryBuffer(nv12.len() as u32)
                    .map_err(|e| format!("MFCreateMemoryBuffer failed: {e}"))?;
                let mut ptr = std::ptr::null_mut();
                buffer
                    .Lock(&mut ptr, None, None)
                    .map_err(|e| format!("Buffer Lock failed: {e}"))?;
                std::ptr::copy_nonoverlapping(nv12.as_ptr(), ptr, nv12.len());
                buffer
                    .Unlock()
                    .map_err(|e| format!("Buffer Unlock failed: {e}"))?;
                buffer
                    .SetCurrentLength(nv12.len() as u32)
                    .map_err(|e| format!("SetCurrentLength failed: {e}"))?;
                sample
                    .AddBuffer(&buffer)
                    .map_err(|e| format!("AddBuffer failed: {e}"))?;

                let frame_dur_100ns = (10_000_000u64 / self.fps.max(1) as u64) as i64;
                let pts_100ns = (self.frame_index as i64) * frame_dur_100ns;
                self.frame_index = self.frame_index.wrapping_add(1);
                let _ = sample.SetSampleTime(pts_100ns);
                let _ = sample.SetSampleDuration(frame_dur_100ns);

                let mut out_packets = Vec::new();
                if self.event_gen.is_some() {
                    while self.need_input_ready == 0 {
                        let ev_gen = self.event_gen.as_ref().unwrap().clone();
                        let ev = ev_gen
                            .GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(0))
                            .map_err(|e| format!("Async MFT GetEvent failed: {e}"))?;
                        let ev_type = ev.GetType().unwrap_or(0);
                        if ev_type == METransformNeedInput.0 as u32 {
                            self.need_input_ready += 1;
                        } else if ev_type == METransformHaveOutput.0 as u32 {
                            self.drain_one_output(&mut out_packets)?;
                        }
                    }
                    self.need_input_ready -= 1;
                    self.transform
                        .ProcessInput(0, &sample, 0)
                        .map_err(|e| format!("Async ProcessInput failed: {e}"))?;

                    // Drain available events without blocking if output isn't ready yet, or wait briefly for low-latency output
                    let deadline = Instant::now() + Duration::from_millis(40);
                    while out_packets.is_empty() && Instant::now() < deadline {
                        let ev_gen = self.event_gen.as_ref().unwrap().clone();
                        match ev_gen.GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(
                            MF_EVENT_FLAG_NO_WAIT.0 as u32,
                        )) {
                            Ok(ev) => {
                                let ev_type = ev.GetType().unwrap_or(0);
                                if ev_type == METransformNeedInput.0 as u32 {
                                    self.need_input_ready += 1;
                                } else if ev_type == METransformHaveOutput.0 as u32 {
                                    self.drain_one_output(&mut out_packets)?;
                                }
                            }
                            Err(err) if err.code() == MF_E_NO_EVENTS_AVAILABLE => {
                                std::thread::sleep(Duration::from_millis(1));
                            }
                            Err(err) => return Err(format!("Async GetEvent poll failed: {err}")),
                        }
                    }
                } else {
                    self.transform
                        .ProcessInput(0, &sample, 0)
                        .map_err(|e| format!("Sync ProcessInput failed: {e}"))?;
                    loop {
                        match self.drain_one_output(&mut out_packets) {
                            Ok(true) => continue,
                            Ok(false) => break,
                            Err(e) => return Err(e),
                        }
                    }
                }

                Ok(out_packets)
            }
        }

        unsafe fn drain_one_output(
            &mut self,
            out_packets: &mut Vec<(bool, Vec<u8>)>,
        ) -> Result<bool, String> {
            let mut out_sample_holder = if self.provides_output_samples {
                None
            } else {
                let s = MFCreateSample().map_err(|e| format!("MFCreateSample out failed: {e}"))?;
                let b = MFCreateMemoryBuffer(self.output_buf_size)
                    .map_err(|e| format!("MFCreateMemoryBuffer out failed: {e}"))?;
                s.AddBuffer(&b).map_err(|e| e.to_string())?;
                Some(s)
            };

            let mut out_buf = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: ManuallyDrop::new(out_sample_holder.take()),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            }];
            let mut status: u32 = 0;
            let res = self.transform.ProcessOutput(0, &mut out_buf, &mut status);
            let sample = ManuallyDrop::take(&mut out_buf[0].pSample);
            let events = ManuallyDrop::take(&mut out_buf[0].pEvents);
            drop(events);

            match res {
                Ok(()) => {
                    if let Some(sample) = sample {
                        let clean_point =
                            sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
                        let buf = sample
                            .ConvertToContiguousBuffer()
                            .map_err(|e| format!("ConvertToContiguousBuffer failed: {e}"))?;
                        let mut ptr = std::ptr::null_mut();
                        let mut len = 0u32;
                        buf.Lock(&mut ptr, None, Some(&mut len))
                            .map_err(|e| format!("Output buffer Lock failed: {e}"))?;
                        let raw = std::slice::from_raw_parts(ptr, len as usize).to_vec();
                        let _ = buf.Unlock();
                        if !raw.is_empty() {
                            let (is_key, normalized) = self.normalize_annex_b(clean_point, raw);
                            out_packets.push((is_key, normalized));
                        }
                    }
                    Ok(true)
                }
                Err(err) if err.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => Ok(false),
                Err(err) if err.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    if let Ok(new_out) = self.transform.GetOutputAvailableType(0, 0) {
                        let _ = self.transform.SetOutputType(0, &new_out, 0);
                    }
                    Ok(false)
                }
                Err(err) => Err(format!("ProcessOutput failed: {err}")),
            }
        }

        fn normalize_annex_b(&mut self, clean_point: bool, data: Vec<u8>) -> (bool, Vec<u8>) {
            let mut has_sps = false;
            let mut has_pps = false;
            let mut has_idr = false;
            for (start, end) in iter_annex_b_nals(&data) {
                let nal = &data[start..end];
                let sc_len = if data[start..].starts_with(&[0, 0, 0, 1]) {
                    4
                } else {
                    3
                };
                if nal.len() <= sc_len {
                    continue;
                }
                let nal_type = nal[sc_len] & 0x1f;
                match nal_type {
                    7 => {
                        has_sps = true;
                        self.cached_sps = Some(nal.to_vec());
                    }
                    8 => {
                        has_pps = true;
                        self.cached_pps = Some(nal.to_vec());
                    }
                    5 => has_idr = true,
                    _ => {}
                }
            }
            let is_key = clean_point || has_idr;
            if is_key && (!has_sps || !has_pps) {
                if let (Some(sps), Some(pps)) = (&self.cached_sps, &self.cached_pps) {
                    let mut combined = Vec::with_capacity(sps.len() + pps.len() + data.len());
                    if !has_sps {
                        combined.extend_from_slice(sps);
                    }
                    if !has_pps {
                        combined.extend_from_slice(pps);
                    }
                    combined.extend_from_slice(&data);
                    return (true, combined);
                }
            }
            (is_key, data)
        }
    }

    fn iter_annex_b_nals(data: &[u8]) -> Vec<(usize, usize)> {
        let mut starts = Vec::new();
        let mut i = 0usize;
        while i + 3 <= data.len() {
            if i + 4 <= data.len() && data[i..i + 4] == [0, 0, 0, 1] {
                starts.push(i);
                i += 4;
            } else if data[i..i + 3] == [0, 0, 1] {
                starts.push(i);
                i += 3;
            } else {
                i += 1;
            }
        }
        let mut ranges = Vec::with_capacity(starts.len());
        for idx in 0..starts.len() {
            let s = starts[idx];
            let e = starts.get(idx + 1).copied().unwrap_or(data.len());
            ranges.push((s, e));
        }
        ranges
    }

    pub fn create_d3d11_device() -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
        unsafe {
            let mut device = None;
            let mut context = None;
            let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .map_err(|e| format!("D3D11CreateDevice failed: {e}"))?;
            let device = device.ok_or_else(|| "D3D11CreateDevice returned None".to_string())?;
            let context = context.ok_or_else(|| "D3D11 context returned None".to_string())?;
            if let Ok(mt) = device.cast::<ID3D11Multithread>() {
                let _ = mt.SetMultithreadProtected(true);
            }
            Ok((device, context))
        }
    }

    pub fn start_native_capture(
        cfg: NativeScreenConfig,
        video_tx: Arc<(std::sync::Mutex<VecDeque<Vec<u8>>>, Notify)>,
        err_tx: tokio::sync::mpsc::UnboundedSender<crate::ClientEvent>,
        ended_tx: Option<tokio::sync::mpsc::UnboundedSender<u64>>,
    ) -> Result<ScreenVideoCapturer, String> {
        let share_id = cfg.share_id;
        let stop = Arc::new(AtomicBool::new(false));
        let force_keyframe = Arc::new(AtomicBool::new(true));
        let stop_flag = Arc::clone(&stop);
        let kf_flag = Arc::clone(&force_keyframe);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);

        let join = std::thread::Builder::new()
            .name("squadtalk-screen-video".into())
            .spawn(move || {
                let run_res = unsafe {
                    run_capture_loop(cfg, stop_flag.clone(), kf_flag, video_tx, &ready_tx)
                };
                match run_res {
                    Ok(window_closed) => {
                        if window_closed && !stop_flag.load(Ordering::Relaxed) {
                            if let Some(tx) = ended_tx {
                                let _ = tx.send(share_id);
                            }
                        }
                    }
                    Err(err) => {
                        let _ = ready_tx.send(Err(err.clone()));
                        let _ = err_tx.send(crate::ClientEvent::Error(format!(
                            "Screen video capture error: {err}"
                        )));
                        if !stop_flag.load(Ordering::Relaxed) {
                            if let Some(tx) = ended_tx {
                                let _ = tx.send(share_id);
                            }
                        }
                    }
                }
            })
            .map_err(|e| format!("Failed to spawn screen video thread: {e}"))?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(ScreenVideoCapturer {
                share_id,
                stop,
                force_keyframe,
                join: Some(join),
            }),
            Ok(Err(err)) => {
                stop.store(true, Ordering::Relaxed);
                let _ = join.join();
                Err(err)
            }
            Err(_) => {
                stop.store(true, Ordering::Relaxed);
                let _ = join.join();
                Err("Screen video thread ended before initialization".into())
            }
        }
    }

    unsafe fn create_capture_item(kind: &str, handle: i64) -> Result<GraphicsCaptureItem, String> {
        let interop: IGraphicsCaptureItemInterop =
            windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
                .map_err(|e| format!("IGraphicsCaptureItemInterop unavailable: {e}"))?;
        if kind == "monitor" {
            let hmon = HMONITOR(handle as isize as *mut core::ffi::c_void);
            interop
                .CreateForMonitor(hmon)
                .map_err(|e| format!("CreateForMonitor failed: {e}"))
        } else {
            let hwnd = HWND(handle as isize as *mut core::ffi::c_void);
            interop
                .CreateForWindow(hwnd)
                .map_err(|e| format!("CreateForWindow failed: {e}"))
        }
    }

    unsafe fn run_capture_loop(
        cfg: NativeScreenConfig,
        stop: Arc<AtomicBool>,
        force_keyframe: Arc<AtomicBool>,
        video_tx: Arc<(std::sync::Mutex<VecDeque<Vec<u8>>>, Notify)>,
        ready_tx: &mpsc::SyncSender<Result<(), String>>,
    ) -> Result<bool, String> {
        let ro_hr = RoInitialize(RO_INIT_MULTITHREADED);
        let _ro = ro_hr.is_ok().then_some(RoGuard);
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).map_err(|e| format!("MFStartup failed: {e}"))?;
        let _mf = MfGuard;

        let (d3d_device, d3d_ctx) = create_d3d11_device()?;
        let dxgi_device: IDXGIDevice = d3d_device.cast().map_err(|e| e.to_string())?;
        let winrt_device_unk = CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device)
            .map_err(|e| format!("CreateDirect3D11DeviceFromDXGIDevice failed: {e}"))?;
        let winrt_device: IDirect3DDevice = winrt_device_unk.cast().map_err(|e| e.to_string())?;

        let item = create_capture_item(&cfg.source_kind, cfg.source_handle)?;
        let item_size = item
            .Size()
            .map_err(|e| format!("GraphicsCaptureItem::Size failed: {e}"))?;
        let src_w = item_size.Width.max(64) as u32;
        let src_h = item_size.Height.max(64) as u32;
        let (enc_w, enc_h) = fit_even_dimensions(src_w, src_h, cfg.max_width, cfg.max_height);

        let frame_pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &winrt_device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            SizeInt32 {
                Width: src_w as i32,
                Height: src_h as i32,
            },
        )
        .map_err(|e| format!("CreateFreeThreaded failed: {e}"))?;

        let session: GraphicsCaptureSession = frame_pool
            .CreateCaptureSession(&item)
            .map_err(|e| format!("CreateCaptureSession failed: {e}"))?;
        let _ = session.SetIsCursorCaptureEnabled(true);
        let _ = session.SetIsBorderRequired(false);
        session
            .StartCapture()
            .map_err(|e| format!("StartCapture failed: {e}"))?;

        let mut scaler = GpuScaler::new(&d3d_device, src_w, src_h, enc_w, enc_h)?;
        let mut encoder = H264Encoder::new(enc_w, enc_h, cfg.fps, cfg.bitrate_bps)?;
        let mut nv12_buf = vec![0u8; (enc_w * enc_h * 3 / 2) as usize];
        let mut has_frame = false;
        let mut pool_w = src_w;
        let mut pool_h = src_h;
        let mut seq: u32 = 0;

        let _ = ready_tx.send(Ok(()));

        let frame_interval = Duration::from_secs_f64(1.0 / cfg.fps.max(1) as f64);
        let mut next_tick = Instant::now();
        let target_hwnd = if cfg.source_kind == "window" {
            Some(HWND(cfg.source_handle as isize as *mut core::ffi::c_void))
        } else {
            None
        };
        let mut source_closed = false;

        while !stop.load(Ordering::Relaxed) {
            if let Some(hwnd) = target_hwnd {
                if !IsWindow(Some(hwnd)).as_bool() {
                    source_closed = true;
                    break;
                }
            }
            let mut latest_frame = None;
            while let Ok(f) = frame_pool.TryGetNextFrame() {
                latest_frame = Some(f);
            }

            if let Some(frame) = latest_frame {
                let csize = frame.ContentSize().unwrap_or(SizeInt32 {
                    Width: pool_w as i32,
                    Height: pool_h as i32,
                });
                let cw = csize.Width.max(64) as u32;
                let ch = csize.Height.max(64) as u32;
                if cw != pool_w || ch != pool_h {
                    pool_w = cw;
                    pool_h = ch;
                    let _ = frame_pool.Recreate(
                        &winrt_device,
                        DirectXPixelFormat::B8G8R8A8UIntNormalized,
                        2,
                        SizeInt32 {
                            Width: pool_w as i32,
                            Height: pool_h as i32,
                        },
                    );
                    let (new_ew, new_eh) =
                        fit_even_dimensions(pool_w, pool_h, cfg.max_width, cfg.max_height);
                    if new_ew != encoder.width || new_eh != encoder.height {
                        encoder = H264Encoder::new(new_ew, new_eh, cfg.fps, cfg.bitrate_bps)?;
                        nv12_buf.resize((new_ew * new_eh * 3 / 2) as usize, 0);
                        force_keyframe.store(true, Ordering::Relaxed);
                    }
                    scaler =
                        GpuScaler::new(&d3d_device, pool_w, pool_h, encoder.width, encoder.height)?;
                } else if scaler.src_w != cw || scaler.src_h != ch {
                    scaler = GpuScaler::new(&d3d_device, cw, ch, encoder.width, encoder.height)?;
                }

                if let Ok(surface) = frame.Surface() {
                    if let Ok(access) = surface.cast::<IDirect3DDxgiInterfaceAccess>() {
                        if let Ok(src_tex) = access.GetInterface::<ID3D11Texture2D>() {
                            if scaler
                                .convert_to_nv12(&d3d_ctx, &src_tex, &mut nv12_buf)
                                .is_ok()
                            {
                                has_frame = true;
                            }
                        }
                    }
                }
            }

            let want_kf = force_keyframe.swap(false, Ordering::Relaxed);
            if has_frame {
                if let Ok(encoded_list) = encoder.encode_nv12(&nv12_buf, want_kf) {
                    for (is_key, payload) in encoded_list {
                        if payload.is_empty() || payload.len() > MAX_SCREEN_FRAME_BYTES {
                            continue;
                        }
                        let codec = if is_key {
                            SCREEN_CODEC_H264_KEY
                        } else {
                            SCREEN_CODEC_H264_DELTA
                        };
                        let hdr = ScreenFrameHeader {
                            share_id: cfg.share_id,
                            sender_id: cfg.sender_id,
                            sequence: seq,
                            width: encoder.width as u16,
                            height: encoder.height as u16,
                            codec,
                            payload_len: payload.len() as u32,
                        };
                        seq = seq.wrapping_add(1);
                        let mut packet =
                            Vec::with_capacity(SCREEN_FRAME_HEADER_LEN + payload.len());
                        let mut hdr_bytes = [0u8; SCREEN_FRAME_HEADER_LEN];
                        hdr.encode(&mut hdr_bytes);
                        packet.extend_from_slice(&hdr_bytes);
                        packet.extend_from_slice(&payload);

                        push_video_packet(&video_tx, packet);
                    }
                }
            }

            next_tick += frame_interval;
            let now = Instant::now();
            if next_tick > now {
                std::thread::sleep(next_tick - now);
            } else {
                next_tick = now;
            }
        }

        let _ = session.Close();
        let _ = frame_pool.Close();
        drop(d3d_ctx);
        drop(d3d_device);
        Ok(source_closed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn list_capture_sources_returns_monitors() {
        let sources = list_screen_capture_sources();
        assert!(
            sources.iter().any(|s| s.kind == "monitor"),
            "expected at least one monitor capture source"
        );
    }

    #[cfg(windows)]
    #[test]
    fn mf_h264_encoder_produces_annex_b_1080p_60fps() {
        use windows::Win32::Media::MediaFoundation::{
            MFShutdown, MFStartup, MFSTARTUP_NOSOCKET, MF_VERSION,
        };
        use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
        unsafe {
            let ro = RoInitialize(RO_INIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).expect("MFStartup");
            let mut enc = win::H264Encoder::new(1920, 1080, 60, 12_000_000)
                .expect("Media Foundation H.264 encoder should initialize at 1920x1080@60");
            let mut nv12 = vec![128u8; 1920 * 1080 * 3 / 2];
            let mut total_bytes = 0usize;
            let mut saw_key = false;
            let t0 = std::time::Instant::now();
            for i in 0..12 {
                // Vary a block of pixels slightly so encoder emits delta frames too
                nv12[i * 100] = (i * 20) as u8;
                let pkts = enc.encode_nv12(&nv12, i == 0).expect("encode_nv12");
                for (is_key, data) in pkts {
                    if is_key {
                        saw_key = true;
                        assert!(
                            data.windows(4).any(|w| w == [0, 0, 0, 1])
                                || data.windows(3).any(|w| w == [0, 0, 1]),
                            "expected Annex-B start code in H.264 keyframe"
                        );
                    }
                    total_bytes += data.len();
                }
            }
            let elapsed = t0.elapsed();
            eprintln!(
                "encoded 12x 1080p frames in {:?} ({} KB total)",
                elapsed,
                total_bytes / 1024
            );
            assert!(saw_key, "expected at least one H.264 keyframe");
            assert!(total_bytes > 0);
            drop(enc);
            let _ = MFShutdown();
            if ro.is_ok() {
                RoUninitialize();
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn wgc_monitor_capture_produces_encoded_frames() {
        let sources = list_screen_capture_sources();
        let monitor = sources
            .into_iter()
            .find(|s| s.kind == "monitor")
            .expect("primary monitor");
        let mailbox = Arc::new((std::sync::Mutex::new(VecDeque::new()), Notify::new()));
        let (ev_tx, _ev_rx) = tokio::sync::mpsc::unbounded_channel();
        let cap = ScreenVideoCapturer::start(
            NativeScreenConfig {
                share_id: 1,
                sender_id: 1,
                source_kind: monitor.kind,
                source_handle: monitor.handle,
                max_width: 1920,
                max_height: 1080,
                fps: 60,
                bitrate_bps: 12_000_000,
            },
            Arc::clone(&mailbox),
            ev_tx,
            None,
        )
        .expect("WGC capture should start on primary monitor");
        std::thread::sleep(std::time::Duration::from_millis(250));
        let frame = mailbox.0.lock().unwrap().pop_front();
        drop(cap);
        assert!(
            frame.is_some(),
            "expected at least one captured & H.264 encoded frame"
        );
        let raw = frame.unwrap();
        let hdr_buf: [u8; SCREEN_FRAME_HEADER_LEN] =
            raw[..SCREEN_FRAME_HEADER_LEN].try_into().unwrap();
        let hdr = ScreenFrameHeader::decode(&hdr_buf).expect("valid header");
        assert!(hdr.codec == SCREEN_CODEC_H264_KEY || hdr.codec == SCREEN_CODEC_H264_DELTA);
        eprintln!(
            "WGC captured {}x{} codec={} payload={}B",
            hdr.width, hdr.height, hdr.codec, hdr.payload_len
        );
    }
}
