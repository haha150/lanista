use std::process::Command;

#[test]
fn missing_credentials_still_write_ansible_json() -> std::io::Result<()> {
    let message = concat!(
        "Missing mandatory parameters. Check --url, --username, ",
        "and auth method (--password OR --token and --secret).\n"
    );
    let empty = b"{\"AB\":{\"hosts\":[]},\"_meta\":{\"hostvars\":{}},\"all\":{\"hosts\":[]}}\n";
    for (args, expected) in [
        (&["--list"][..], &empty[..]),
        (&["--host", "AB-web", "--pretty"][..], &b"{}\n"[..]),
        // Go's fallback checks the host flag even when --list was also supplied.
        (&["--list", "--host=AB-web"][..], &b"{}\n"[..]),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_dynamic-inventory"))
            .env_clear()
            .env("LANISTA_RANGE_ID", "AB")
            .args(args)
            .output()?;
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert_eq!(output.stdout, expected, "{args:?}");
        assert_eq!(output.stderr, message.as_bytes(), "{args:?}");
    }
    Ok(())
}
