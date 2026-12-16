use super::*;
use melody_engine::link::Invitation;
use std::{
    ffi::{CStr, c_char},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use tokio::sync::oneshot;

static BUS: OnceLock<&'static Bus> = OnceLock::new();
static LOCKED: AtomicBool = AtomicBool::new(false);
static NEXT: AtomicU64 = AtomicU64::new(1);
static SCAN: Mutex<Option<Scan>> = Mutex::new(None);

struct Scan {
    id: u64,
    result: oneshot::Sender<Option<Zeroizing<String>>>,
}

unsafe extern "C" {
    fn melody_scan(id: u64);
    fn melody_uncover(ticket: u64);
}

#[unsafe(no_mangle)]
unsafe extern "C" fn melody_start(path: *const c_char) -> ! {
    use nsh_platform_ios::{AppOptions, AppSource, Root, run_app};
    let path = unsafe { CStr::from_ptr(path) }.to_str().expect("storage");
    BUS.get_or_init(|| Bus::init(path.into()));
    run_app(AppSource::Rust(Root::of::<App>()), AppOptions::default())
}

pub(super) fn bus() -> &'static Bus {
    BUS.get().expect("client not ready")
}

pub fn screen_locked() -> bool {
    LOCKED.load(Ordering::Acquire)
}

static COVER: AtomicU64 = AtomicU64::new(0);

#[unsafe(no_mangle)]
extern "C" fn melody_protected_data(available: bool) {
    let was_locked = LOCKED.swap(!available, Ordering::AcqRel);
    if !available && !was_locked {
        invalidate();
    }
}

fn invalidate() {
    SCAN.lock().unwrap().take();
    if let Some(bus) = BUS.get() {
        bus.lock();
    }
}

#[unsafe(no_mangle)]
extern "C" fn melody_resume(ticket: u64, expired: bool) {
    if expired {
        invalidate();
    }
    COVER.store(ticket, Ordering::Release);
}

pub(super) fn uncover(ui: Ui) {
    let ticket = COVER.load(Ordering::Acquire);
    if ticket == 0 || screen_locked() || lifecycle() != Lifecycle::Active {
        return;
    }
    if ui.status.with_untracked(|s| s.generation) == ui.bus.snapshot().generation
        && COVER
            .compare_exchange(ticket, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    {
        unsafe { melody_uncover(ticket) };
    }
}

#[unsafe(no_mangle)]
extern "C" fn melody_network(available: bool) {
    melody_engine::transport::network_changed(available)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn melody_scanned(id: u64, bytes: *const u8, size: usize) {
    let Some(scan) = SCAN.lock().unwrap().take_if(|s| s.id == id) else {
        return;
    };
    let value = if bytes.is_null() || size > 512 {
        None
    } else {
        std::str::from_utf8(unsafe { std::slice::from_raw_parts(bytes, size) })
            .ok()
            .filter(|s| Invitation::valid(s))
            .map(|s| Zeroizing::new(s.to_owned()))
    };
    let _ = scan.result.send(value);
}

pub(super) fn scanner(a: Ui) -> View {
    button(a.t("扫描二维码", "Scan QR code"), false, move || {
        if a.scanner.get_untracked() != 0 || !a.bus.snapshot().unlocked {
            return;
        }
        let generation = a.bus.snapshot().generation;
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let (result, incoming) = oneshot::channel();
        *SCAN.lock().unwrap() = Some(Scan { id, result });
        a.scanner.set(1);
        a.alert.set(String::new());
        unsafe { melody_scan(id) };
        drop(spawn(async move {
            let code = incoming.await;
            let frame = a.bus.snapshot();
            if !frame.unlocked
                || frame.generation != generation
                || a.page.get_untracked() != Page::Pair
                || a.scanner.get_untracked() != 1
                || NEXT.load(Ordering::Relaxed) != id + 1
            {
                return;
            }
            a.scanner.set(0);
            if let Ok(Some(code)) = code {
                a.code.set(code.to_string());
                a.alert.set(
                    a.t(
                        "已识别邀请码，请确认后请求加入。",
                        "Code ready. Review and request access.",
                    )
                    .into(),
                );
            } else {
                a.alert.set(
                    a.t(
                        "未读取到有效邀请码，请重试或手动输入。",
                        "No valid invitation. Try again or enter it manually.",
                    )
                    .into(),
                );
            }
        }));
    })
}
