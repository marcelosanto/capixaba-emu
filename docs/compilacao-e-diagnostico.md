# Compilação e diagnóstico (interno)

Android e desktop (eframe) vivem no repo irmão `../retronox`
(layout lado a lado; o core daqui é dependência por caminho).
Lá: `sh build-linux.sh`, `sh build-windows.sh`,
`sh build-apk.sh` (APK debug) e `sh build-apk.sh --bundle`
(AAB sem assinatura), com o identificador
`br.com.capixabaapps.retronox`. Se você usava o aplicativo SDL
antigo, mantenha-o instalado até conferir os dados. Selecione a
pasta dos jogos no novo app. Os saves .sav ao lado das ROMs são
compartilháveis. Estados e ajustes internos de outro aplicativo
precisam de migração separada.

Estrutura deste repo: crate `capixaba-emu` na raiz (só core),
`crates/capixaba-frontend` (lógica compartilhada: archive,
capas, cor, cheats, escrita atômica) e `crates/retronox-r36s`
(frontend SDL + CLI, binário `capixaba-emu`).

## Preparar o R36S

No PC Linux, instale o alvo com `rustup target add aarch64-unknown-linux-gnu`
e disponibilize `aarch64-linux-gnu-gcc` no PATH. O script gera uma biblioteca
temporária para linkedição. O Arch-R precisa da SDL2 real em execução.
Para verificar o instalador, use `sh scripts/teste-archr.sh` no PC.

O R36S usa SDL2. Gere o pacote de diagnóstico com
`sh scripts/build-dev.sh r36s`. Em `capixaba_log-emu`, o CSV registra
a frequência observada e a política do cluster da CPU 0 a cada 60 quadros.
Compare `cpu_mhz` com `cpu_max_mhz` e `cpu_hw_max_mhz`. Se o limite
configurado cair para 600 enquanto o máximo físico continua maior,
investigue a política de energia. Se apenas a frequência observada cair,
confira a carga no mesmo intervalo. Campos vazios indicam dados indisponíveis.


### R36S — áudio e laços de espera

No EmulationStation, escolha `capixaba_log-emu`. Em Senhor dos Anéis e
FF6, confira **Jogo → Frameskip → Auto** e mantenha a velocidade em 1×.
Uma configuração salva pode substituir o padrão. Compare a mesma cena,
sem menu, nas duas versões. O arquivo CSV continua em
`/storage/teste-emu/logs/`. Nenhuma configuração é alterada pelo LOG.

- `frameskip_modo` mostra o ajuste ao fechar o bloco. Para comparar blocos
  completos em Auto, procure `auto_quadros_1x=60`. `auto_pulados` e
  `turbo_pulados` separam os motivos dos saltos. O total anterior também
  inclui os saltos fixos.
- `audio_ritmo` é a estimativa suavizada do período real dividida pelo
  período nominal, limitada a 0,85–1,60, na última entrega de áudio.
  Em 1× com déficit leve e reserva suficiente, o R36S repete trechos
  semelhantes com transição gradual para preservar o tom. Com menos de
  25% da reserva ou compensação acima de 15%, a interpolação pode baixar
  o tom. A reprodução acompanha a velocidade do jogo.
  Compare `audio_underruns` e `audio_fila_ms` com a escuta no aparelho.
- `poll_dispstat`, `poll_vcount` e `poll_if` estimam ciclos entre leituras
  recorrentes no mesmo endereço de instrução, a até 16 instruções de
  distância. Divida pelo valor de `ciclos_total` quando positivo. Os campos
  `pc_*` registram o último PC candidato em hexadecimal, não necessariamente
  o mais frequente. O LOG observa os laços sem pular instruções.

## Teste repetível de GBA no PC

Use cópias da ROM e do estado. O comando abaixo parte da abertura e pulsa
Start por quatro quadros a cada 127 e A por três a cada 53, desde o quadro
zero. O roteiro pode permanecer em menus ou avançar diálogos sozinho.

```sh
cargo run --locked --release -p retronox-r36s --features dev-tools -- bench-state jogo.gba - 3600 leve auto
```

Substitua o hífen pela cópia do estado para repetir uma cena. CAPGBA02
não identifica a ROM. Use apenas estados de origem conhecida. CAPGBA03
valida também a identidade do jogo. A ferramenta não grava a bateria.
O modo `leve` mede o core com agrupamento de esperas. O modo `perfil`
executa cada instrução para contar os acessos. Compare o hash dos dois
modos com a mesma entrada, ROM, estado e duração. O script
`scripts/medir-ab.py` também aceita `--entrada auto`.

## Treino PGO e versão

Use a opção PGO do pacote de desenvolvimento no R36S e copie os arquivos
.profraw para o PC. Use o mesmo código e a mesma versão de LLVM no treino
e na otimização. Execute `PERFIS=/pasta/perfis sh scripts/build-dev.sh r36s`
e compare log-base e log nas mesmas cenas. O pacote público contém apenas
o executável normal. No PC, o pacote de diagnóstico usa bench-state sem SDL.

O script `python3 scripts/nova-versao.py --patch "Nota da versão"` atualiza
as três crates, Cargo.lock e novidades.md. Sem --patch, avança a letra de
desenvolvimento. O aplicativo tem versionamento próprio. Ao adotar um core
novo em ../retronox, execute lá
`cargo update --offline -p capixaba-emu -p capixaba-frontend` e confira o diff.
Para manter a compilação reproduzível, fixe a revisão correspondente do
core no workflow do aplicativo.

## Conferir o ZIP antes da tag

A partir da raiz, com zip, unzip e readelf instalados, execute

```sh
sh scripts/build-r36s.sh
sh scripts/gerar-banco-cheats.sh
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1 | tr -d '-')
sh scripts/empacotar-release.sh "$version" target/aarch64-unknown-linux-gnu/r36s/capixaba-emu dist
sh scripts/verificar-release.sh "$version" dist
```

A CI verifica dev e main. A tag v seguida da versão exibida deve apontar
para o commit testado. Só a tag dispara a publicação.
