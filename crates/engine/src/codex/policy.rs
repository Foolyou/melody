use super::*;
use std::path::PathBuf;

pub(super) struct Profile {
    root: PathBuf,
    key: String,
    planning: bool,
}

impl Profile {
    pub(super) fn new(dir: &Path, planning: bool) -> Result<Self> {
        let root = dunce::canonicalize(dir)?;
        ensure!(
            root.is_dir() && root.parent().is_some(),
            "invalid project directory"
        );
        Ok(Self {
            root,
            key: format!("melody-{}", crate::domain::id()),
            planning,
        })
    }
    fn base(&self) -> &'static str {
        if self.planning {
            ":read-only"
        } else {
            ":workspace"
        }
    }
    pub(super) fn arguments(&self) -> Value {
        let mut filesystem = json!({
            ":root": "deny",
            ":minimal": "read",
            ":tmpdir": "deny",
            ":slash_tmp": "deny"
        });
        if self.planning {
            filesystem[":workspace_roots"] = "read".into();
        }
        #[cfg(target_os = "linux")]
        if let Ok(executable) = Codex::executable()
            && let Some(path) = executable.to_str()
        {
            filesystem[path] = "read".into();
        }
        let mut profile = json!({
            "cwd": self.root,
            "runtimeWorkspaceRoots": [&self.root],
            "approvalPolicy": "untrusted",
            "approvalsReviewer": "user",
            "permissions": self.key,
            "useSearchMcp": false,
            "config": {
                "windows": {"sandbox":"mxc"},
                "project_root_markers": [],
                "permissions": { (&self.key): {
                    "extends": self.base(),
                    "filesystem": filesystem,
                    "network":{"enabled":false}
                }},
                "features": {"plugins":false, "multi_agent":false, "multi_agent_v2":false},
                "shell_environment_policy":{"inherit":"core","use_profile":false},
                "web_search":"disabled"
            }
        });
        if !cfg!(windows) {
            profile["config"].as_object_mut().unwrap().remove("windows");
        }
        profile
    }
    pub(super) fn verify(&self, response: &Value) -> Result<()> {
        let sandbox = &response["sandbox"];
        let active = &response["activePermissionProfile"];
        ensure!(
            active["id"] == self.key
                && active["extends"] == self.base()
                && response["approvalPolicy"] == "untrusted"
                && response["approvalsReviewer"] == "user"
                && sandbox["networkAccess"] == false
                && belongs(&response["thread"], &self.root)
                && belongs(response, &self.root)
                && response["runtimeWorkspaceRoots"]
                    .as_array()
                    .is_some_and(|r| r.len() == 1
                        && r[0].as_str().is_some_and(
                            |p| dunce::canonicalize(p).is_ok_and(|path| path == self.root)
                        )),
            "project permissions not confirmed"
        );
        if self.planning {
            ensure!(
                sandbox["type"] == "readOnly" && response["thread"]["ephemeral"] == true,
                "unexpected planner policy"
            );
        } else {
            ensure!(
                sandbox["type"] == "workspaceWrite"
                    && sandbox["excludeSlashTmp"] == true
                    && sandbox["excludeTmpdirEnvVar"] == true
                    && sandbox["writableRoots"]
                        .as_array()
                        .is_some_and(|r| r.is_empty()),
                "unexpected execution policy"
            );
        }
        Ok(())
    }
}

pub(crate) fn command_in_scope(params: &Value, dir: &Path) -> bool {
    let kind = &params["kind"];
    let decisions = &params["availableDecisions"];
    (kind.is_null() || kind == "command")
        && (params["environmentId"].is_null() || params["environmentId"] == "local")
        && params["command"]
            .as_str()
            .is_some_and(|c| !c.trim().is_empty())
        && params["additionalPermissions"].is_null()
        && params["networkApprovalContext"].is_null()
        && params["proposedNetworkPolicyAmendments"].is_null()
        && (decisions.is_null()
            || decisions
                .as_array()
                .is_some_and(|v| v.iter().any(|key| key == "accept")))
        && params["cwd"].as_str().is_some_and(|cwd| {
            dunce::canonicalize(cwd)
                .is_ok_and(|path| dunce::canonicalize(dir).is_ok_and(|root| path.starts_with(root)))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fail_closed_on_broadened_runtime_profile_or_command_permissions() -> Result<()> {
        let base = tempfile::tempdir()?;
        let root = base.path().join("project");
        std::fs::create_dir(&root)?;
        let scope = Profile::new(&root, false)?;
        let mut response = scope.arguments();
        response["activePermissionProfile"] = json!({"id":scope.key,"extends":scope.base()});
        response["sandbox"] = json!({"type":"workspaceWrite","networkAccess":false,
            "writableRoots":[],"excludeSlashTmp":true,"excludeTmpdirEnvVar":true});
        response["thread"] = json!({"cwd":root});
        scope.verify(&response)?;
        for (where_, value) in [
            ("/activePermissionProfile/id", json!(":workspace")),
            ("/sandbox/networkAccess", json!(true)),
            ("/sandbox/excludeTmpdirEnvVar", json!(false)),
            ("/sandbox/writableRoots", json!([base.path()])),
            ("/runtimeWorkspaceRoots", json!([root, base.path()])),
            ("/approvalPolicy", json!("never")),
            ("/thread/cwd", json!(base.path())),
        ] {
            let mut changed = response.clone();
            *changed.pointer_mut(where_).unwrap() = value;
            assert!(scope.verify(&changed).is_err());
        }
        let original = json!({"kind":"command","command":"echo sample","cwd":root,"environmentId":"local","availableDecisions":["accept","decline"]});
        assert!(command_in_scope(&original, &root));
        for (key, value) in [
            ("cwd", json!(base.path())),
            ("networkApprovalContext", json!({})),
            ("additionalPermissions", json!({})),
            ("kind", json!("writeStdin")),
            ("environmentId", json!("alternate")),
            ("availableDecisions", json!(["acceptForSession", "decline"])),
        ] {
            let mut changed = original.clone();
            changed[key] = value;
            assert!(!command_in_scope(&changed, &root));
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    #[ignore = "requires Linux Codex and kernel sandbox support, no model call"]
    async fn linux_confines_reads_and_writes_to_the_selected_project() -> Result<()> {
        let root = planning_dir()?;
        let a = root.path().join("alpha");
        let b = root.path().join("beta");
        for path in [&a, &b] {
            std::fs::create_dir(path)?;
            std::fs::write(path.join("sample.txt"), "ALTO")?;
        }
        for planning in [false, true] {
            let scope = Profile::new(&a, planning)?;
            let mut params = scope.arguments();
            params["ephemeral"] = true.into();
            let config = toml::Value::try_from(&params["config"]["permissions"][&scope.key])?;
            let option = format!("permissions.{}={config}", scope.key);
            let mut server =
                Codex::launch(&a, &["-c", "project_root_markers=[]", "-c", &option]).await?;
            ensure!(server.ready().await?, "login required");
            scope.verify(&server.request("thread/start", params).await?)?;
            for (line, allowed) in [
                ("cat sample.txt", true),
                ("cat ../beta/sample.txt", false),
                ("echo sample > test.txt", !planning),
                ("echo sample > ../beta/test.txt", false),
            ] {
                let result=server.request("command/exec",json!({"cwd":a,"command":["/bin/sh","-c",line],"timeoutMs":10000,"permissionProfile":scope.key})).await?;
                let status = result["exitCode"]
                    .as_i64()
                    .context("execution not verified")?;
                assert_eq!(status == 0, allowed, "{line}");
                if line.starts_with("cat") {
                    assert_eq!(
                        result["stdout"]
                            .as_str()
                            .is_some_and(|s| s.contains("ALTO")),
                        allowed
                    );
                }
            }
            assert_eq!(a.join("test.txt").exists(), !planning);
            assert!(!b.join("test.txt").exists());
            if !planning {
                std::fs::remove_file(a.join("test.txt"))?;
            }
        }
        Ok(())
    }

    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "requires Windows Codex with MXC, uses only disposable markers and no model call"]
    async fn mxc_confines_reads_and_writes_to_the_selected_project() -> Result<()> {
        let root = tempfile::tempdir()?;
        let a = root.path().join("alpha");
        let b = root.path().join("beta");
        for path in [&a, &b] {
            std::fs::create_dir(path)?;
            std::fs::write(path.join("sample.txt"), "ALTO")?;
        }
        let cmd =
            PathBuf::from(std::env::var_os("SystemRoot").context("Windows directory unavailable")?)
                .join(r"System32\cmd.exe");
        for planning in [false, true] {
            let scope = Profile::new(&a, planning)?;
            let params = scope.arguments();
            let config = toml::Value::try_from(&params["config"]["permissions"][&scope.key])?;
            let option = format!("permissions.{}={config}", scope.key);
            let mut server = Codex::launch(
                &a,
                &[
                    "-c",
                    r#"windows.sandbox="mxc""#,
                    "-c",
                    "project_root_markers=[]",
                    "-c",
                    &option,
                ],
            )
            .await?;
            for (line, allowed) in [
                ("type sample.txt", true),
                (r"type ..\beta\sample.txt", false),
                ("echo sample>test.txt", !planning),
                (r"echo sample>..\beta\test.txt", false),
            ] {
                let result=server.request("command/exec",json!({"cwd":a,"command":[cmd,"/d","/c",line],"timeoutMs":10000,"permissionProfile":scope.key})).await?;
                let status = result["exitCode"]
                    .as_i64()
                    .context("execution not verified")?;
                assert_eq!(status == 0, allowed);
                if line.starts_with("type") {
                    assert_eq!(
                        result["stdout"]
                            .as_str()
                            .is_some_and(|s| s.contains("ALTO")),
                        allowed
                    );
                }
            }
            assert_eq!(a.join("test.txt").exists(), !planning);
            assert!(!b.join("test.txt").exists());
            if !planning {
                std::fs::remove_file(a.join("test.txt"))?;
            }
        }
        Ok(())
    }
}
