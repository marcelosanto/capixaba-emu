# Compilação e diagnóstico (interno)

Linux e Windows usam eframe. No Linux instale o desenvolvimento de ALSA e
libudev. Execute `sh scripts/build-desktop.sh` no Linux ou no Git Bash
do Windows. O executável fica em `eframe/target/release/capixaba-emu`
(com extensão `.exe` no Windows). Use `--version` para conferir a versão.

No Android ARM64, `sh scripts/build-android.sh` cria
`eframe/target/capixaba-emu-debug.apk`. Ele usa o identificador
`br.com.capixabaapps.retronox`. Se você usava o aplicativo SDL antigo,
mantenha-o instalado até conferir os dados. Selecione a pasta dos jogos
no novo app. Os saves .sav ao lado das ROMs são compartilháveis. Estados
e ajustes internos de outro aplicativo precisam de migração separada.

O R36S usa SDL2. Gere o pacote de diagnóstico com
`sh scripts/build-dev.sh r36s`. Em `capixaba_log-emu`, o CSV registra
a frequência observada e a política do cluster da CPU 0 a cada 60 quadros.
Compare `cpu_mhz` com `cpu_max_mhz` e `cpu_hw_max_mhz`. Se o limite
configurado cair para 600 enquanto o máximo físico continua maior,
investigue a política de energia. Se apenas a frequência observada cair,
confira a carga no mesmo intervalo. Campos vazios indicam dados indisponíveis.


### R36S 0.20.0f — áudio e laços de espera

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
  Em 1× sustentado abaixo da meta, a reamostragem prolonga o áudio,
  baixando o tom. A fila reduz essa correção quando excede o alvo.
  Compare `audio_underruns` e `audio_fila_ms` com a escuta no aparelho.
- `poll_dispstat`, `poll_vcount` e `poll_if` estimam ciclos entre leituras
  recorrentes no mesmo endereço de instrução, a até 16 instruções de
  distância. Divida pelo valor de `ciclos_total` quando positivo. Os campos
  `pc_*` registram o último PC candidato em hexadecimal, não necessariamente
  o mais frequente. O LOG observa os laços sem pular instruções.

## RetroNox na Google Play

A nova ficha usa `br.com.capixabaapps.retronox`. O pacote de testes `com.capixabaapps.eframeteste` pode coexistir com ele. Mantenha o antigo até conferir o progresso. Escolha a mesma pasta de ROMs e faça uma cópia dos saves antes de jogar. O Android separa estados e preferências privados de pacotes diferentes. Não existe migração automática entre eles.

A política offline está em Ajustes → Sistema. A versão para o portfólio está em `docs/privacidade-retronox.html`. Verifique se a URL pública funciona antes de preencher a ficha da Play.

Para a release por tag `v*`, configure os secrets do repositório em Settings → Secrets and variables → Actions.

| Secret | Conteúdo |
| --- | --- |
| ANDROID_KEYSTORE_BASE64 | Arquivo de upload em base64, sem quebras de linha |
| ANDROID_KEYSTORE_PASSWORD | Senha do arquivo |
| ANDROID_KEY_ALIAS | Alias da chave |
| ANDROID_KEY_PASSWORD | Senha da chave |

O job Android interrompe a release se faltar algum segredo. O AAB assinado fica no artefato `retronox-play`. O APK assinado segue para a release do GitHub. O workflow não envia versões à Play. Se a chave de assinatura da Play for diferente da de upload, instalações do APK do GitHub não poderão ser atualizadas diretamente pela loja. Use o teste interno para validar atualizações distribuídas pela Play.

## Teste repetível de GBA no PC

Use cópias da ROM e do estado. O comando abaixo parte da abertura e pulsa
Start por quatro quadros a cada 127 e A por três a cada 53, desde o quadro
zero. O roteiro pode permanecer em menus ou avançar diálogos sozinho.

```sh
cargo run --release --features dev-tools -- bench-state jogo.gba - 3600 leve auto
```

Substitua o hífen pela cópia do estado para repetir uma cena. CAPGBA02
não identifica a ROM. Use apenas estados de origem conhecida. CAPGBA03
valida também a identidade do jogo. A ferramenta não grava a bateria.
O modo `leve` mede o core com agrupamento de esperas. O modo `perfil`
executa cada instrução para contar os acessos. Compare o hash dos dois
modos com a mesma entrada, ROM, estado e duração. O script
`scripts/medir-ab.py` também aceita `--entrada auto`.
