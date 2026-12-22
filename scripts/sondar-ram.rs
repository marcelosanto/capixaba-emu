//! Sonda opcional para jogos que param no menu sem entrada. Não abre saves.
use capixaba_emu::{gba::Gba, Input, System};
use std::{
    env, fs,
    io::{self, Write},
    path::PathBuf,
};

fn main() -> io::Result<()> {
    let rom = PathBuf::from(
        env::args_os()
            .nth(1)
            .expect("Informe uma cópia .gba extraída"),
    );
    assert!(rom
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gba")));
    let mut gba = Gba::benchmark_boot(fs::read(rom)?.into());
    gba.profile().unwrap().enabled = true;
    let mut out = io::BufWriter::new(io::stdout().lock());
    writeln!(out, "quadro,instrucoes,ciclos,poll_ram,pc_ram,endereco_ram")?;
    for n in 0..3600 {
        gba.set_input(Input {
            start: n % 127 < 4,
            a: n % 53 < 3,
            ..Input::default()
        });
        gba.profile().unwrap().reset();
        gba.run_frame();
        let p = gba.profile().unwrap();
        writeln!(
            out,
            "{n},{},{},{},{:08x},{:08x}",
            p.instructions, p.total_cycles, p.poll_cycles[3], p.poll_pc[3], p.ram_addr
        )?;
    }
    out.flush()
}
