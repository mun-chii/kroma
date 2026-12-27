fn main() {
    println!("cargo:rustc-check-cfg=cfg(has_v2)");
    println!("cargo:rerun-if-changed=src/views/v2_private.rs");
    if std::path::Path::new("src/views/v2_private.rs").exists() {
        println!("cargo:rustc-cfg=has_v2");
    }

    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=assets/kroma.ico");
        println!("cargo:rerun-if-changed=assets/kroma.rc");

        let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR not set");
        let res_path = std::path::Path::new(&out_dir).join("kroma.res");

        // Используем rc.exe из Windows SDK (без внешних зависимостей)
        let rc_bin = std::env::var("RC_EXE")
            .ok()
            .filter(|s| std::path::Path::new(s).is_file())
            .or_else(|| {
                let candidate = r"C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\rc.exe";
                std::path::Path::new(candidate)
                    .is_file()
                    .then(|| candidate.to_string())
            })
            .unwrap_or_else(|| "rc.exe".to_string());

        let status = std::process::Command::new(&rc_bin)
            .args([
                "/nologo",
                "/fo",
                res_path.to_str().expect("valid res path"),
                "assets/kroma.rc",
            ])
            .status();

        if let Ok(st) = status {
            if st.success() {
                println!("cargo:rustc-link-arg-bins={}", res_path.display());
            } else {
                println!("cargo:warning=rc.exe exited with {st}; exe icon skipped");
            }
        } else {
            println!("cargo:warning=rc.exe not found; exe icon skipped");
        }
    }
}
