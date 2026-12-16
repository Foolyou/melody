use anyhow::{Result, anyhow, ensure};
use ndk_sys::*;
use std::{
    ffi::{c_char, c_void},
    ptr::null_mut,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

#[link(name = "camera2ndk")]
unsafe extern "C" {}

struct Device {
    manager: *mut ACameraManager,
    ids: *mut ACameraIdList,
    camera: *mut ACameraDevice,
    reader: *mut AImageReader,
    session: *mut ACameraCaptureSession,
    outputs: *mut ACaptureSessionOutputContainer,
    output: *mut ACaptureSessionOutput,
    request: *mut ACaptureRequest,
    target: *mut ACameraOutputTarget,
}
impl Drop for Device {
    fn drop(&mut self) {
        unsafe {
            if !self.session.is_null() {
                ACameraCaptureSession_stopRepeating(self.session);
                ACameraCaptureSession_close(self.session);
            }
            if !self.camera.is_null() {
                ACameraDevice_close(self.camera);
            }
            if !self.request.is_null() {
                ACaptureRequest_free(self.request);
            }
            if !self.target.is_null() {
                ACameraOutputTarget_free(self.target);
            }
            if !self.outputs.is_null() {
                ACaptureSessionOutputContainer_free(self.outputs);
            }
            if !self.output.is_null() {
                ACaptureSessionOutput_free(self.output);
            }
            if !self.reader.is_null() {
                AImageReader_delete(self.reader);
            }
            if !self.ids.is_null() {
                ACameraManager_deleteCameraIdList(self.ids);
            }
            if !self.manager.is_null() {
                ACameraManager_delete(self.manager);
            }
        }
    }
}
struct Image(*mut AImage);
impl Drop for Image {
    fn drop(&mut self) {
        unsafe { AImage_delete(self.0) }
    }
}
unsafe extern "C" fn disconnected(_: *mut c_void, _: *mut ACameraDevice) {}
unsafe extern "C" fn camera_error(_: *mut c_void, _: *mut ACameraDevice, _: i32) {}
unsafe extern "C" fn state_changed(_: *mut c_void, _: *mut ACameraCaptureSession) {}
fn check(status: i32) -> Result<()> {
    ensure!(status == 0, "camera unavailable");
    Ok(())
}
impl Device {
    fn back_facing(&self, id: *const c_char) -> bool {
        unsafe {
            let mut metadata = null_mut();
            if ACameraManager_getCameraCharacteristics(self.manager, id, &mut metadata).0 != 0
                || metadata.is_null()
            {
                return false;
            }
            let mut entry = std::mem::MaybeUninit::uninit();
            let rear = if ACameraMetadata_getConstEntry(
                metadata,
                acamera_metadata_tag::ACAMERA_LENS_FACING.0,
                entry.as_mut_ptr(),
            )
            .0 == 0
            {
                let value = entry.assume_init();
                value.count > 0 && !value.data.u8_.is_null() && *value.data.u8_ == 1
            } else {
                false
            };
            ACameraMetadata_free(metadata);
            rear
        }
    }
    fn start() -> Result<Self> {
        let mut d = Device {
            manager: unsafe { ACameraManager_create() },
            ids: null_mut(),
            camera: null_mut(),
            reader: null_mut(),
            session: null_mut(),
            outputs: null_mut(),
            output: null_mut(),
            request: null_mut(),
            target: null_mut(),
        };
        ensure!(!d.manager.is_null(), "camera not supported");
        unsafe {
            check(ACameraManager_getCameraIdList(d.manager, &mut d.ids).0)?;
            let ids = d
                .ids
                .as_ref()
                .ok_or_else(|| anyhow!("camera unavailable"))?;
            ensure!(
                ids.numCameras > 0 && !ids.cameraIds.is_null(),
                "camera unavailable"
            );
            let choices = std::slice::from_raw_parts(ids.cameraIds, ids.numCameras as usize);
            let id = choices
                .iter()
                .copied()
                .find(|p| !p.is_null() && d.back_facing(*p))
                .ok_or_else(|| anyhow!("no rear camera"))?;
            let mut camera_callbacks = ACameraDevice_StateCallbacks {
                context: null_mut(),
                onDisconnected: Some(disconnected),
                onError: Some(camera_error),
            };
            check(
                ACameraManager_openCamera(d.manager, id, &mut camera_callbacks, &mut d.camera).0,
            )?;
            check(
                AImageReader_new(
                    640,
                    480,
                    AIMAGE_FORMATS::AIMAGE_FORMAT_YUV_420_888.0 as i32,
                    3,
                    &mut d.reader,
                )
                .0,
            )?;
            let mut window = null_mut();
            check(AImageReader_getWindow(d.reader, &mut window).0)?;
            check(ACaptureSessionOutputContainer_create(&mut d.outputs).0)?;
            check(ACaptureSessionOutput_create(window, &mut d.output).0)?;
            check(ACaptureSessionOutputContainer_add(d.outputs, d.output).0)?;
            check(ACameraOutputTarget_create(window, &mut d.target).0)?;
            check(
                ACameraDevice_createCaptureRequest(
                    d.camera,
                    ACameraDevice_request_template::TEMPLATE_PREVIEW,
                    &mut d.request,
                )
                .0,
            )?;
            check(ACaptureRequest_addTarget(d.request, d.target).0)?;
            let callbacks = ACameraCaptureSession_stateCallbacks {
                context: null_mut(),
                onClosed: Some(state_changed),
                onReady: Some(state_changed),
                onActive: Some(state_changed),
            };
            check(
                ACameraDevice_createCaptureSession(d.camera, d.outputs, &callbacks, &mut d.session)
                    .0,
            )?;
            let mut seq = 0;
            check(
                ACameraCaptureSession_setRepeatingRequest(
                    d.session,
                    null_mut(),
                    1,
                    &mut d.request,
                    &mut seq,
                )
                .0,
            )?;
        }
        Ok(d)
    }
    fn frame(&self) -> Result<Option<Zeroizing<Vec<u8>>>> {
        unsafe {
            let mut p = null_mut();
            if AImageReader_acquireLatestImage(self.reader, &mut p).0 != 0 || p.is_null() {
                return Ok(None);
            }
            let image = Image(p);
            let (mut data, mut len, mut stride, mut width, mut height) = (null_mut(), 0, 0, 0, 0);
            check(AImage_getWidth(image.0, &mut width).0)?;
            check(AImage_getHeight(image.0, &mut height).0)?;
            check(AImage_getPlaneRowStride(image.0, 0, &mut stride).0)?;
            check(AImage_getPlaneData(image.0, 0, &mut data, &mut len).0)?;
            ensure!(
                width == 640
                    && height == 480
                    && (640..=8192).contains(&stride)
                    && len >= stride * 479 + 640
                    && !data.is_null(),
                "invalid frame"
            );
            let raw = std::slice::from_raw_parts(data, len as usize);
            let mut pixels = Zeroizing::new(Vec::with_capacity(640 * 480));
            for row in raw.chunks(stride as usize).take(480) {
                pixels.extend_from_slice(&row[..640]);
            }
            Ok(Some(pixels))
        }
    }
}

enum Sample {
    Code(Zeroizing<String>),
    Preview(Vec<u8>),
    Error,
}
fn scan(send: &std::sync::mpsc::SyncSender<Sample>) -> Result<()> {
    let camera = Device::start()?;
    let mut qr = quircs::Quirc::default();
    let start = Instant::now();
    let mut last = Instant::now();
    while start.elapsed() < Duration::from_secs(50) {
        std::thread::sleep(Duration::from_millis(100));
        let Some(luma) = camera.frame()? else {
            ensure!(last.elapsed() < Duration::from_secs(4), "camera stalled");
            continue;
        };
        last = Instant::now();
        for item in qr.identify(640, 480, &luma).flatten() {
            if let Ok(valid) = item.decode()
                && valid.payload.len() <= 512
                && let Ok(text) = String::from_utf8(valid.payload)
            {
                let value = Zeroizing::new(text);
                if melody_engine::link::Invitation::valid(&value) {
                    let _ = send.send(Sample::Code(value));
                    return Ok(());
                }
            }
        }
        let mut rgba = Vec::with_capacity(240 * 240 * 4);
        for y in 0..240 {
            for x in 0..240 {
                let v = luma[(479 - x * 2) * 640 + 80 + y * 2];
                rgba.extend_from_slice(&[v, v, v, 255]);
            }
        }
        if let Err(std::sync::mpsc::TrySendError::Disconnected(_)) =
            send.try_send(Sample::Preview(rgba))
        {
            return Ok(());
        }
    }
    Err(anyhow!("scan timed out"))
}
use super::{Page, Ui, button, help, link, view};
use nsh::permissions::{self, Permission};
use nsh_core::{element::ImageSrc, prelude::*};

pub(super) fn permission(a: Ui) {
    effect(move || {
        if a.scanner.get() != 1 {
            return;
        }
        drop(spawn(async move {
            let answer = permissions::request(&["android.permission.CAMERA"]).await;
            if a.scanner.get_untracked() != 1
                || a.page.get_untracked() != Page::Pair
                || !a.bus.snapshot().unlocked
            {
                return;
            }
            if answer.is_ok_and(|v| v.first() == Some(&Permission::Granted)) {
                a.scanner.set(2);
            } else {
                a.scanner.set(0);
                a.alert.set(
                    a.t(
                        "未获相机权限，可粘贴邀请码。",
                        "Camera access unavailable. Paste the invitation instead.",
                    )
                    .into(),
                );
            }
        }));
    });
}
pub(super) fn scanner(a: Ui) -> View {
    view().child(dynamic(move || match a.scanner.get() {
        1 => view().child(help(a.t("等待相机授权…", "Waiting for permission…"))),
        2 => preview(a),
        _ => button(a.t("扫描二维码", "Scan QR code"), false, move || {
            a.alert.set(String::new());
            a.scanner.set(1);
        }),
    }))
}
fn preview(a: Ui) -> View {
    let (tx, rx) = std::sync::mpsc::sync_channel(2);
    let started = std::thread::Builder::new()
        .name("melody-scan".into())
        .spawn(move || {
            if scan(&tx).is_err() {
                let _ = tx.send(Sample::Error);
            }
        });
    if started.is_err() {
        return link(a.t("关闭相机", "Close camera"), move || {
            a.scanner.set(0)
        });
    }
    let frame = signal_with(None::<ImageSrc>, SignalEquals::Never);
    drop(set_interval(Duration::from_millis(85), move || {
        if !a.bus.snapshot().unlocked
            || a.page.get_untracked() != Page::Pair
            || a.scanner.get_untracked() != 2
        {
            return;
        }
        use std::sync::mpsc::TryRecvError::*;
        match rx.try_recv() {
            Ok(Sample::Code(code)) => {
                a.code.set(code.to_string());
                a.alert.set(
                    a.t(
                        "已识别邀请码，请确认后请求加入。",
                        "Code ready. Review and request access.",
                    )
                    .into(),
                );
                a.scanner.set(0);
            }
            Ok(Sample::Preview(rgba)) => frame.set(Some(ImageSrc::rgba(240, 240, rgba))),
            Err(Empty) => {}
            Err(Disconnected) | Ok(Sample::Error) => {
                a.alert.set(
                    a.t(
                        "未能完成扫码。可重试或粘贴邀请码。",
                        "Scan unavailable. Try again or paste the code.",
                    )
                    .into(),
                );
                a.scanner.set(0);
            }
        }
    }));
    view()
        .gap_2()
        .child(help(a.t(
            "请将可信设备的二维码放在画面中央。",
            "Center the QR code from your trusted device.",
        )))
        .child(
            view()
                .h(px(224.))
                .items_center()
                .justify_center()
                .child(dynamic(move || {
                    if let Some(source) = frame.get() {
                        view().child(image(source).w(px(224.)).h(px(224.)))
                    } else {
                        view().child(help(a.t("正在打开相机…", "Opening camera…")))
                    }
                })),
        )
        .child(link(a.t("关闭相机", "Close camera"), move || {
            a.scanner.set(0)
        }))
}
