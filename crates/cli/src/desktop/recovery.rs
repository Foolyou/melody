use super::{confirm, password, read, show_code};
use crate::{Config, Path, PathBuf, Result, ensure, json, write_private};
use melody_engine::{
    recovery::{open_card, seal_card},
    sdk::Sdk,
    security::Recovery,
    store::Store,
};
use std::io::{IsTerminal, stdout};

fn seed(c: &Config, reuse: bool) -> Result<Recovery> {
    ensure!(
        c.interactive && stdout().is_terminal(),
        "interactive input required"
    );
    if reuse {
        return Recovery::parse(&read(
            c,
            "Recovery code or 24 words",
            "恢复码或 24 个词",
            true,
        )?);
    }
    let fresh = Recovery::generate();
    c.print(
        "Keep the next code offline, separate from the encrypted recovery file. Both are needed.",
        "离线保存以下凭据，并与加密恢复文件分开保管。恢复时两者都需要。",
        serde_json::Value::Null,
    );
    show_code(&fresh.grouped())?;
    println!("{}", *fresh.words());
    Ok(fresh)
}
pub(super) async fn enable(
    c: &Config,
    sdk: &mut Sdk,
    out: Option<PathBuf>,
    reuse: bool,
) -> Result<()> {
    if sdk.current()?.view.protected {
        ensure!(out.is_none() && !reuse, "recovery already enabled");
        sdk.backup().await?;
    } else {
        let path = out.ok_or_else(|| anyhow::anyhow!("choose a new recovery file with --out"))?;
        ensure!(!path.exists(), "cannot create private file");
        let key = seed(c, reuse)?;
        c.print(
            "Confirm after saving the code. This enables automatic encrypted backups.",
            "确认已离线保存恢复凭据后，启用自动加密备份。",
            serde_json::Value::Null,
        );
        confirm(c)?;
        write_private(&path, &seal_card(&sdk.current()?.link, &key)?)?;
        sdk.configure_backup(&key).await?;
    }
    c.print(
        "Encrypted backup confirmed",
        "已确认加密备份",
        json!({"backup":"current"}),
    );
    Ok(())
}
pub(super) async fn restore(
    c: &Config,
    dir: &Path,
    card: PathBuf,
    out: PathBuf,
    identity_only: bool,
    reuse: bool,
) -> Result<()> {
    ensure!(
        c.interactive && stdout().is_terminal(),
        "interactive input required"
    );
    ensure!(
        !out.exists() && std::fs::metadata(&card)?.len() <= 128 * 1024,
        "invalid recovery file"
    );
    let pass = password(c)?;
    let exists = Store::exists(dir);
    if !exists {
        ensure!(
            *pass == *read(c, "Confirm new master password", "再次输入新主密码", true)?,
            "password mismatch"
        );
    }
    let prior = seed(c, true)?;
    let route = open_card(&std::fs::read(card)?, &prior)?;
    let mut sdk = if exists {
        Sdk::open(dir, &pass)?
    } else {
        Sdk::create(dir, &pass)?
    };
    ensure!(
        !sdk.book.spaces.contains_key(&route.space),
        "already joined"
    );
    let next = seed(c, reuse)?;
    ensure!(
        *prior.root_seed() != *next.root_seed(),
        "fresh credentials required"
    );
    c.print("Verify the trusted Manager fingerprint. Confirm to revoke old devices and replace the recovery key for this space.",
        "核对原 Manager 指纹。确认后将撤销此工作区的旧设备，并替换恢复凭据。",json!({"manager":route.peer.short()}));
    if identity_only {
        c.print("If the backup is missing, restore control using the live Manager. No missing data will be reconstructed.",
            "若备份缺失，仅凭在线 Manager 恢复控制权。不会补造已丢失的历史。",serde_json::Value::Null);
    }
    confirm(c)?;
    write_private(&out, &seal_card(&route, &next)?)?;
    let verified = Box::pin(sdk.recover(route, &prior, &next, identity_only)).await?;
    c.print(
        "New device confirmed. Previous access revoked.",
        "新设备已接管，旧权限已撤销。",
        json!({"rotated":true,"previous_backup_verified":verified}),
    );
    sdk.backup().await?;
    c.print(
        "New encrypted backup confirmed",
        "新加密备份已确认",
        json!({"backup":"current"}),
    );
    Ok(())
}
