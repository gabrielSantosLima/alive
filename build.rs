use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=.git/HEAD");
    println!("cargo:rerun-if-changed=.git/packed-refs");
    println!("cargo:rerun-if-changed=.git/refs/tags");
    println!("cargo:rerun-if-env-changed=ALIVE_VERSION");

    let fallback = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let (display, numeric) = resolve_version(&fallback);
    println!("cargo:rustc-env=ALIVE_VERSION={display}");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let mut res = winres::WindowsResource::new();
    res.set_icon("assets/logo.ico");
    res.set("ProductName", "Alive");
    res.set("FileDescription", "Alive - Screen Recorder");
    res.set("CompanyName", "Alive");
    res.set("LegalCopyright", "MIT");
    res.set("OriginalFilename", "alive.exe");
    res.set("FileVersion", &numeric);
    res.set("ProductVersion", &display);

    if let Err(error) = res.compile() {
        println!("cargo:warning=could not embed the icon: {error}");
    }
}

/// Resolves the version from the closest `vX.Y.Z` git tag so the binary always
/// reports the version that is actually being built.
fn resolve_version(fallback: &str) -> (String, String) {
    let Some(tag) = git_describe() else {
        return (fallback.to_string(), numeric_version(fallback));
    };

    let Some(body) = tag.strip_prefix('v') else {
        return (fallback.to_string(), numeric_version(fallback));
    };
    let (body, dirty) = match body.strip_suffix("-dirty") {
        Some(body) => (body, true),
        None => (body, false),
    };

    let mut parts = body.rsplitn(3, '-');
    let Some(hash) = parts.next() else {
        return (fallback.to_string(), numeric_version(fallback));
    };
    let Some(count) = parts.next().and_then(|count| count.parse::<u32>().ok()) else {
        return (fallback.to_string(), numeric_version(fallback));
    };
    let Some(core) = parts.next().filter(|core| is_version_core(core)) else {
        return (fallback.to_string(), numeric_version(fallback));
    };

    let numeric = format!("{}.{}", numeric_core(core), count.min(65_535));
    if count == 0 && !dirty {
        (core.to_string(), numeric)
    } else {
        let mut display = format!("{core}-dev.{count}+{hash}");
        if dirty {
            display.push_str(".dirty");
        }
        (display, numeric)
    }
}

fn git_describe() -> Option<String> {
    let output = Command::new("git")
        .args(["describe", "--tags", "--match", "v[0-9]*", "--long", "--dirty"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.is_empty() { None } else { Some(text) }
}

fn is_version_core(core: &str) -> bool {
    let mut parts = core.split('.');
    let numeric = |part: &str| !part.is_empty() && part.parse::<u32>().is_ok();
    matches!((parts.next(), parts.next(), parts.next(), parts.next()), (Some(a), Some(b), Some(c), None) if numeric(a) && numeric(b) && numeric(c))
}

fn numeric_core(core: &str) -> String {
    let mut numbers = core
        .split('.')
        .map(|part| part.parse::<u32>().unwrap_or(0));
    let mut version = String::new();
    for _ in 0..3 {
        if !version.is_empty() {
            version.push('.');
        }
        version.push_str(&numbers.next().unwrap_or(0).to_string());
    }
    version
}

fn numeric_version(version: &str) -> String {
    format!("{}.0", numeric_core(version))
}
