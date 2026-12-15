use serde_json::json;
use std::process::ExitCode;

pub fn chinese(explicit: Option<&str>) -> bool {
    if let Some(lang) = explicit {
        return lang == "zh";
    }
    #[cfg(windows)]
    {
        let lang = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
        if lang != 0 {
            return (lang & 0x3ff) == 4;
        }
    }
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
        .is_some_and(|value| value.starts_with("zh"))
}

pub fn parse_error() -> ExitCode {
    let args: Vec<_> = std::env::args_os().collect();
    let zh = if args.windows(2).any(|p| p[0] == "--lang" && p[1] == "en")
        || args.iter().any(|p| p == "--lang=en")
    {
        false
    } else {
        args.windows(2).any(|p| p[0] == "--lang" && p[1] == "zh")
            || args.iter().any(|p| p == "--lang=zh")
            || chinese(None)
    };
    failure("invalid arguments", args.iter().any(|s| s == "--json"), zh)
}

pub fn failure(reason: &str, structured: bool, zh: bool) -> ExitCode {
    let (code, key, en, cn) = match reason {
        "invalid arguments"
        | "invalid projects"
        | "missing project"
        | "invalid instance"
        | "invalid endpoint"
        | "invalid instance address"
        | "invalid duration"
        | "use at least ten characters"
        | "password mismatch"
        | "startup path too long"
        | "invalid recovery file"
        | "choose a new recovery file with --out" => (
            2,
            "input",
            "Check arguments and input with --help",
            "请检查参数和输入，使用 --help 查看用法",
        ),
        "instance not initialized" => (
            2,
            "not_initialized",
            "Initialize the instance first",
            "请先初始化实例",
        ),
        "interactive input required" => (
            3,
            "interactive_required",
            "Interactive input required",
            "请在交互终端中确认",
        ),
        "unlock required" | "authentication failed" | "incorrect password or damaged database" => (
            3,
            "locked",
            "Check the master password and local data",
            "请核对主密码与本机数据",
        ),
        "operation not allowed"
        | "device authorization unavailable"
        | "fresh credentials required"
        | "recovery enrollment rejected"
        | "recovery unavailable"
        | "recovery rejected"
        | "monitor unavailable"
        | "local instance required"
        | "read only" => (
            3,
            "access_denied",
            "Authorization required or expired",
            "授权不可用或已过期",
        ),
        "untrusted checkpoint"
        | "trust check failed"
        | "manager identity mismatch"
        | "backup missing or altered"
        | "wrong receipt" => (3, "untrusted", "Trust check failed", "身份或完整性校验失败"),
        "service did not start"
        | "service not running"
        | "service still running"
        | "QUIC unavailable"
        | "endpoint unavailable"
        | "server confirmation unavailable"
        | "IPC timed out"
        | "not connected" => (
            4,
            "unavailable",
            "Check service status and connectivity",
            "请检查服务状态与网络",
        ),
        "current archive missing" => (
            4,
            "backup_missing",
            "Current backup unavailable",
            "当前备份不可用",
        ),
        "startup update denied"
        | "startup entry conflict"
        | "already initialized"
        | "recovery already enabled"
        | "cannot create private file"
        | "operation rejected; refresh before retry"
        | "existing space or identity mismatch" => (
            5,
            "conflict",
            "Check existing state before continuing",
            "请先检查当前状态或已有配置",
        ),
        "backup not confirmed"
        | "recovery not confirmed"
        | "unconfirmed or rejected response"
        | "delivery unconfirmed" => (
            6,
            "unconfirmed",
            "Check the original receipt before retrying",
            "结果待核对，请先核查原操作回执",
        ),
        _ => (
            1,
            "failed",
            "Operation failed. Check the instance and access.",
            "操作失败，请核对实例和权限。",
        ),
    };
    let message = if zh { cn } else { en };
    if structured {
        eprintln!("{}", json!({"code":key,"error":message}));
    } else {
        eprintln!("{message}");
    }
    ExitCode::from(code)
}
