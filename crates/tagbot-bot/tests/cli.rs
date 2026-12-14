//! tagbot/__main__.py: errores anteriores a abrir SQLite o conectar con Discord.
use std::process::Command;

#[test]
fn dotenv_and_environment_precedence() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    // Ambas combinaciones son inválidas. Ni siquiera hay un token real en el entorno.
    std::fs::write(
        temp.path().join(".env"),
        "DISCORD_TOKEN='falso'\nCOMMAND_PREFIX=demasiado_largo\n",
    )?;
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tagbot-bot"));
    cmd.env_clear().current_dir(temp.path());
    let invalid = cmd.output()?;
    assert_eq!(invalid.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&invalid.stderr),
        "COMMAND_PREFIX debe tener entre 1 y 10 caracteres.\n"
    );
    let missing = cmd.env("DISCORD_TOKEN", "  ").output()?;
    assert_eq!(missing.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&missing.stderr),
        "Falta DISCORD_TOKEN. Copia .env.example a .env y configura el token del bot.\n"
    );
    assert!(!temp.path().join("data").exists());
    Ok(())
}
