use std::{
    env, io,
    process::{Command, Stdio},
};

fn main() -> io::Result<()> {
    let gui = env::current_exe()?.with_file_name(format!("gitui-rs{}", env::consts::EXE_SUFFIX));
    let mut command = Command::new(gui);
    let mut args = env::args_os().skip(1).peekable();
    if args.peek().is_some() {
        command.args(args);
    } else {
        command.arg(env::current_dir()?);
    }
    // Keep the GUI from holding open pipes owned by the launcher's caller.
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    Ok(())
}
