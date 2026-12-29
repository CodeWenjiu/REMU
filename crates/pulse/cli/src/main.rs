remu_macro::mod_prv!(command, session, skill);

use command::Command;
use session::Session;

fn main() -> anyhow::Result<()> {
    let cli = session::parse_args();
    match cli.command {
        Command::Skill => print!("{}", skill::SKILL_MARKDOWN),
        Command::Diff(args) => session::diff(cli.json, &args)?,
        command => {
            let path = cli.wave.as_deref().ok_or_else(|| {
                anyhow::anyhow!("no waveform file: pass --wave <FILE> or set PULSE_WAVE")
            })?;
            Session::open(path, cli.json)?.run(command)?;
        }
    }
    Ok(())
}
