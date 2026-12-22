# Compilação e diagnóstico (interno)

Linux e Windows usam eframe. No Linux instale o desenvolvimento de ALSA e
libudev. Execute `sh scripts/build-desktop.sh` no Linux ou no Git Bash
do Windows. O executável fica em `eframe/target/release/capixaba-emu`
(com extensão `.exe` no Windows). Use `--version` para conferir a versão.

No Android ARM64, `sh scripts/build-android.sh` cria
`eframe/target/capixaba-emu-debug.apk`. Ele mantém o identificador
`com.capixabaapps.eframeteste`. Se você usava o aplicativo SDL antigo,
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

