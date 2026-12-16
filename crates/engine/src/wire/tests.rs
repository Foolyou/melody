use super::*;
use link::{Reply, Request};

#[test]
fn lookup_status_and_approval_have_stable_bytes() -> Result<()> {
    assert_eq!(&*request(Request::Lookup("key".into())), b"\x62\x03key");
    assert_eq!(&*reply(Reply::Denied), b"\x3a\x00");
    assert_eq!(&*reply(Reply::Ok), b"\x52\x00");
    let approval = d::Command {
        id: "q".into(),
        space: "s".into(),
        epoch: 1,
        issued: 2,
        expires: 3,
        action: d::Action::Decide {
            session: "x".into(),
            approval: "a".into(),
            fingerprint: "p".into(),
            allow: false,
        },
    };
    let expected =
        b"\x0a\x01q\x12\x01s\x18\x01\x20\x02\x28\x03\x6a\x0b\x0a\x01x\x12\x01a\x1a\x01p\x20\x00";
    assert_eq!(&*command(approval), expected);
    assert!(matches!(
        read_command(expected)?.action,
        d::Action::Decide { allow: false, .. }
    ));
    let mut duplicate = expected.to_vec();
    duplicate[13] += 2;
    duplicate.extend([0x20, 1]);
    assert!(read_command(&duplicate).is_err());
    let mut missing = expected[..expected.len() - 2].to_vec();
    missing[13] -= 2;
    assert!(read_command(&missing).is_err());
    assert!(read_command(&expected[..12]).is_err());
    Ok(())
}

#[test]
fn unknown_and_noncanonical_frames_are_not_downgraded() {
    for data in [
        &b""[..],
        b"{}",
        b"\x62\x81\x00x",
        b"\x62\x01x\x62\x01y",
        b"\x62\x01x\xf8\x07\x00",
        b"\x62\x01\xff",
    ] {
        assert!(read_request(data).is_err());
    }
    assert!(read_reply(&[0x3a, 0, 0x52, 0]).is_err());
    assert!(read_reply(br#""Ok""#).is_err());
    assert!(read_reply(&[0xf8, 7, 0]).is_err());
}

#[test]
fn capability_presence_and_role_codes_never_increase_authority() -> Result<()> {
    let mut grant = d::Grant::owner("client".into(), "Fixture".into());
    grant.role = d::Role::Operator;
    grant.projects.insert("work".into());
    grant.nodes.insert("station".into());
    for capabilities in [
        None,
        Some(BTreeSet::new()),
        Some(BTreeSet::from(["codex".into()])),
    ] {
        grant.capabilities = capabilities;
        let draft = Request::Admission {
            candidate: link::Candidate {
                request: "request".into(),
                id: grant.device.clone(),
                name: grant.name.clone(),
                expires: 50,
            },
            grant: Some(Box::new(grant.clone())),
        };
        let Request::Admission {
            grant: Some(result),
            ..
        } = read_request(&request(draft))?
        else {
            anyhow::bail!("missing grant")
        };
        assert_eq!(result.capabilities, grant.capabilities);
        assert_eq!(result.permits("codex"), grant.permits("codex"));
        assert!(!result.admin());
    }
    for invalid in [0, 4, u32::MAX] {
        let mut wire: Access = grant.clone().pack();
        wire.role = invalid;
        assert!(d::Grant::unpack(wire).is_err());
    }
    let mut repeated: Access = grant.pack();
    repeated.nodes.push("station".into());
    assert!(d::Grant::unpack(repeated).is_err());
    Ok(())
}
