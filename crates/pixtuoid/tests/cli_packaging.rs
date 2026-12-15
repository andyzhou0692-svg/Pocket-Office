//! Integration coverage for the `completions` / `man` packaging dispatch in
//! `main.rs`. The clap_complete / clap_mangen GENERATION is unit-tested in
//! `cli.rs`, but the DISPATCH — that the SHELL arg actually reaches clap_complete
//! and that stdout stays the clean artifact channel (tracing → stderr) — had no
//! test tooth (the codecov-excluded `main.rs` arms, #398).

fn run(args: &[&str]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_pixtuoid"))
        .args(args)
        .output()
        .expect("run pixtuoid")
}

#[test]
fn completions_emit_a_shell_script_naming_the_binary() {
    let out = run(&["completions", "bash"]);
    assert!(
        out.status.success(),
        "completions bash exited non-zero: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("pixtuoid"),
        "completion script omits the binary name"
    );
}

#[test]
fn completions_shell_arg_actually_reaches_clap_complete() {
    // Proves the dispatch passes the SHELL through (not a hardcoded one): the bash
    // and zsh completion scripts are structurally different.
    let bash = run(&["completions", "bash"]).stdout;
    let zsh = run(&["completions", "zsh"]).stdout;
    assert_ne!(
        bash, zsh,
        "bash and zsh completions are identical — the shell arg is ignored"
    );
}

#[test]
fn man_emits_roff_to_stdout() {
    let out = run(&["man"]);
    assert!(out.status.success(), "man exited non-zero");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains(".TH"),
        "man output is not roff (.TH header missing)"
    );
}

#[test]
fn companion_snapshot_needs_no_configuration_display_or_second_office() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("no office settings");
    let snapshot = temp.path().join("Vivian snapshot.png");
    let run = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_pixtuoid"))
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("XDG_CONFIG_HOME", &home)
            .env("XDG_CACHE_HOME", &home)
            .env("XDG_STATE_HOME", &home)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .arg("popup")
            .args(args)
            .output()
            .unwrap()
    };
    let path = snapshot.to_str().unwrap();
    let out = run(&["--snapshot", path]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let image = image::open(&snapshot).unwrap().into_rgb8();
    assert_eq!(image.dimensions(), (408, 236));
    assert!(image.pixels().any(|p| p != image.get_pixel(0, 0)));
    std::fs::remove_file(&snapshot).unwrap();
    assert!(run(&["--popup", "--snapshot", path]).status.success());
    assert_eq!(image::open(&snapshot).unwrap().into_rgb8(), image);
    assert!(!run(&[]).status.success());
    assert!(!run(&["--popup"]).status.success());
    assert!(!home.exists());
}

#[cfg(unix)]
#[test]
fn source_install_updates_both_hook_names_and_leaves_local_settings_alone() {
    use std::fs;
    use std::path::Path;

    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let src = home.join("release");
    let bin = home.join(".local/bin");
    fs::create_dir(&src).unwrap();
    let config = home.join(".config/pocket-office/config.toml");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    fs::write(&config, "saved settings").unwrap();
    let install = || {
        std::process::Command::new("sh")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/install-built.sh"))
            .arg(&src)
            .arg(&bin)
            .env("HOME", home)
            .output()
            .unwrap()
    };
    for version in ["old", "new"] {
        fs::write(src.join("pixtuoid"), format!("office:{version}")).unwrap();
        fs::write(src.join("pixtuoid-hook"), format!("hook:{version}")).unwrap();
        let result = install();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(
            fs::read_to_string(bin.join("pocket-office")).unwrap(),
            format!("office:{version}")
        );
        for name in ["pocket-office-hook", "pixtuoid-hook"] {
            assert_eq!(
                fs::read_to_string(bin.join(name)).unwrap(),
                format!("hook:{version}")
            );
        }
        assert_eq!(fs::read_to_string(&config).unwrap(), "saved settings");
    }
    fs::remove_file(src.join("pixtuoid-hook")).unwrap();
    fs::write(src.join("pixtuoid"), "incomplete upgrade").unwrap();
    assert!(!install().status.success());
    assert_eq!(
        fs::read_to_string(bin.join("pocket-office")).unwrap(),
        "office:new"
    );
}
