fn main() -> eframe::Result {
    if matches!(
        std::env::args_os()
            .nth(1)
            .as_deref()
            .and_then(|v| v.to_str()),
        Some("--version" | "-V")
    ) {
        println!("capixaba-emu {}", capixaba_emu::VERSION);
        return Ok(());
    }
    capixaba_eframe_teste::rodar()
}
