//! Add path remapping for the generated WGL bindings in the Cargo target tree.
use std::env;
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let mut incoming = env::args_os().skip(1);
    let Some(rustc) = incoming.next() else {
        return ExitCode::FAILURE;
    };
    let args: Vec<_> = incoming.collect();
    let mut command = Command::new(rustc);
    command.args(&args);
    if args.windows(2).any(|pair| pair[0] == "--crate-name" && pair[1] == "glutin_wgl_sys")
        && let Some(target) = env::var_os("NATURAL_SHAPING_RELEASE_TARGET")
    {
        let path = target.to_string_lossy();
        command.arg(format!("--remap-path-prefix={path}=/build"));
        command.arg(format!("--remap-path-prefix={}=/build", path.replace('\\', "/")));
        command.arg(format!("--remap-path-prefix=\\\\?\\{path}=/build"));
    }
    match command.status() {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(status) => ExitCode::from(status.code().and_then(|v| u8::try_from(v).ok()).unwrap_or(1)),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
