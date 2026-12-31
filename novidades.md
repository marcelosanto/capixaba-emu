# Novidades do Capixaba Emu

## 0.21.1 — 2026-12-31

- Organização interna do app Android/desktop: código quebrado em componentes (biblioteca, telas, painéis, sessão e controles), sem mudar jogos, saves ou ajustes.
- Áudio do desktop sem código inseguro no anel de amostras e comentários do código enxutos, pra facilitar a manutenção.

## 0.21.0 — 2026-12-31

- Menu do R36S enxuto: cada aba abre só com o essencial e o restante fica atrás de Avançado, sem remover nenhum ajuste.
- Abas reordenadas para Jogo, Vídeo, Áudio, Controles e Sistema; Sensor solar só aparece no Boktai e Paleta GB só em GB/GBC.
- Desempenho e diagnóstico no R36S: CPU do GBA em blocos, esperas de polling agrupadas e medição real de busca, leitura, escrita e execução na build LOG.

## 0.20.8b — 2026-12-31

- Diagnóstico no R36S: a build LOG agora mede de verdade quanto do quadro é busca de instrução, leitura, escrita e execução, pra decidir o próximo passo de desempenho do FF6.

## 0.20.8a — 2026-12-31

- Desempenho no R36S: a CPU do GBA roda em blocos até a próxima fronteira de evento, sem voltar ao laço do quadro a cada instrução.
- Esperas de polling em ROM agora são reconhecidas de forma genérica e provada, agrupando voltas inteiras sem mudar ciclos, som ou saves.

## 0.20.8 — 2026-12-30

- Sensor solar do Boktai com nível de luz ajustável no menu (0 escuro a 10 sol forte), nos três jogos da série, e leitura do save corrigida após reiniciar.
- Áudio do R36S sem warble perto de 60 fps: a compensação só atua com a fila baixa, sem depender da latência alvo.
- Pokémon Emerald e esperas de VBlank agrupadas também na build de diagnóstico, com os ciclos no LOG.

## 0.20.6b — 2026-12-30

- Áudio do R36S sem warble perto de 60 fps: a compensação só atua com a fila baixa, sem depender da latência alvo
- Pokémon Emerald e esperas de VBlank agrupadas também na build de diagnóstico, com os ciclos no LOG

## 0.20.6a — 2026-12-30

- Sensor solar do Boktai: o medidor de sol funciona, com nível de luz ajustável no menu Jogo (0 escuro a 10 sol forte).

## 0.20.6 — 2026-12-26

- O R36S passa a compensar pequenas quedas de velocidade com menor alteração do tom do áudio.
- O pacote para Arch-R agora tem verificações de instalação e atualização antes da publicação.
- O core e o R36S passam a ter versão independente do aplicativo para Android e computador.

## 0.20.5 — 2026-12-26

- Corrigida a compilação do core e da versão para R36S após a separação dos aplicativos.

## 0.20.4c — 2026-12-25

- Desempenho no R36S: espera HALT em blocos maiores, mistura de cores da PPU mais rápida e menos alocações no som
- Game Boy e Game Boy Color mais rápidos no caminho de som

## 0.20.4b — 2026-12-25

- O núcleo GBA reconhece mais esperas em RAM nos modos ARM e Thumb e reduz trabalho desnecessário nas filas de áudio.
- O diagnóstico compara versões com entradas repetíveis, mede memória, vídeo e áudio e inclui GB e GBC nas duas velocidades do CGB.

## 0.20.4a — 2026-12-24

- O núcleo GBA reduz o trabalho em esperas repetitivas na memória e simplifica buscas ARM e Thumb na RAM.
- Os testes de desempenho aceitam estados CAPGBA02 e uma sequência repetível de comandos para avançar nos jogos.

## 0.20.4 — 2026-12-24

- Use uma capa PNG com o mesmo nome do jogo na pasta de ROMs. No Android e no computador, o RetroNox dá preferência à sua imagem antes de buscar uma capa online.

## 0.20.3 — 2026-12-23

- RetroNox para Android agora usa o seletor do sistema sem permissões gerais de armazenamento e oferece a política de privacidade offline nos ajustes.
- O desktop usa o seletor nativo de pastas. A capa do último jogo mantém as proporções na tela inicial.
- Simplificamos os ajustes e reforçamos a proteção dos backups.

## 0.20.2 — 2026-12-23

- RetroNox estreia com o ícone Eclipse no Android, Linux e Windows e com o novo nome na interface.

## 0.20.1 — 2026-12-23

- Android, Linux e Windows usam exclusivamente a interface eframe. O R36S mantém a interface SDL2.
- O pacote Android agora usa o ícone do Capixaba Emu e inclui uma opção de geração de Android App Bundle.

## 0.20.0g — 2026-12-22

- Otimizamos a avaliação de condições ARM e Thumb e a composição de linhas sem efeitos de brilho no GBA.
- O pacote de desenvolvimento aceita perfis PGO para o emulador e o LOG, compara execuções e identifica leituras repetidas na RAM.

## 0.20.0f — 2026-12-22

- No R36S, o áudio acompanha quedas sustentadas de velocidade para reduzir interrupções.
- O LOG informa o modo de frameskip, os saltos automáticos e os ciclos estimados em laços de espera.
- O GBA evita trabalho desnecessário nas escritas de ARM e Thumb em RAM.

## 0.20.0e — 2026-12-22

- Capas dos jogos baixam sempre automaticamente, sem opção no menu em nenhum sistema
- Linux, Windows e Android usam a interface eframe; R36S continua em SDL

## 0.20.0d — 2026-12-21

- Linux, Windows e Android usam a interface eframe nos pacotes de distribuição.
- O diagnóstico do R36S registra a política e os limites de frequência da CPU.
- A interface eframe protege a gravação local de saves, backups e estados e mantém a bateria atual ao voltar no tempo.
- O banco de cheats acompanha o APK e pode ser encontrado no pacote portátil e no AppImage.
- Capas dos jogos agora baixam sempre automaticamente, sem opção no menu em nenhum sistema.

## 0.20.0c — 2026-12-21

- Desempenho no R36S: busca de instruções ARM e leitura de dados mais rápidas nos jogos pesados
- Frameskip automático ligado por padrão para jogos pesados
- Novo visual desktop e Android em eframe integrado à fonte (SDL só no R36S)

## 0.20.0b — 2026-12-21

- Corrige tela e menu no retrato e moderniza o visual mobile

## 0.20.0a — 2026-12-21

- Biblioteca mobile em grade com capas, continuar último jogo, favoritos e busca
- Botões touch maiores no Android, retrato estilo console com tela embutida perto dos controles

## 0.20.0 — 2026-12-20

- Versão 0.20 com suporte a Android: modo retrato e paisagem, controles touch com temas, capas automáticas e controles físicos.
- Modo retrato com uma ou duas mãos, ghosting LCD e filtro de escala xBR/hqx.
- Correções de compatibilidade em Final Fantasy VI, Metroid Fusion, GTA Advance e The Knight of Lodis, e leitura de pacotes 7z com várias ROMs.

## 0.19.9 — 2026-12-20

- O ROM Tester compilado pelo projeto usa blocos de áudio maiores para reduzir as interrupções durante o diagnóstico.
- O GBA agora calcula a frequência das notas pela chamada de BIOS MidiKey2Freq, usada em Metroid Fusion e Zero Mission.
- Corrigida a leitura de pacotes 7z com cabeçalho comprimido. É possível listar e extrair jogos individuais pelo terminal.
- Ampliados os testes automáticos de gravação e recuperação de saves.

## 0.19.8d — 2026-12-20

- O diagnóstico de GBA usa menos memória temporária ao identificar as instruções e chamadas de BIOS mais frequentes.
- O ROM Tester pode consultar os registradores entre atualizações do histograma sem recalcular a lista de instruções.

## 0.19.8c — 2026-12-20

- Corrigido o toque nos controles em modo retrato após girar a tela no Android.

## 0.19.8b — 2026-12-20

- Corrigido o travamento na abertura de GTA Advance e em The Knight of Lodis ao descompactar dados do jogo.

## 0.19.8a — 2026-12-20

- Corrigido o travamento das batalhas em Final Fantasy VI Advance que impedia os inimigos de aparecer e os personagens de atacar.
- Corrigida a tela preta durante a história da vacina em Metroid Fusion.

## 0.19.8 — 2026-12-20

- Desktop e Android identificam capas de GB, GBC e GBA pelo CRC32 da ROM e pelo título no catálogo No-Intro, inclusive em ZIP e 7z.
- A busca usa HTTPS e permite tentar novamente após uma falha de conexão sem esperar sete dias.

## 0.19.7b — 2026-12-19

- Correção dev Android: os controles touch voltam a aparecer — o acelerômetro do aparelho era confundido com um controle conectado e escondia a tela de botões.
- Capas: marcador antigo que bloqueava o download é ignorado, o espelho HTTPS é tentado primeiro e o navegador mostra se a capa baixou ou não, com diagnóstico em capas/capas.log.

## 0.19.7a — 2026-12-19

- Correção dev Android: baixar capas não fecha mais o aplicativo; a permissão de internet já estava no pacote e o erro era na conversa com a parte Java ao repetir o download na mesma thread.

## 0.19.7 — 2026-12-19

- Build dev Android para teste: suporte completo a controle com remapeamento, zona morta, analógico como D-pad e turbo opcional; controle conectado esconde os controles touch e desconectar traz de volta.
- Capas dos jogos no Android também pelo espelho HTTPS oficial quando o servidor principal estiver fora do ar, com cache local e opção de desligar.
- Menu: escopo global vira o padrão persistente e tela e filtros salvam de verdade; controles touch aparecem só no Android ou com --touch.

## 0.19.6 — 2026-12-19

- Corrigido um encerramento durante leituras prolongadas do relógio de cartuchos GBA.
- Os estados do GBA agora preservam comunicações em andamento com o relógio do cartucho. Estados anteriores continuam aceitos.
- O benchmark GBA sem estado inicia sempre na mesma data e hora para permitir comparações reproduzíveis. O relógio das partidas normais continua usando a hora local.
- Corrigido o erro de compilação no Linux ao identificar controles pela SDL2.
- Corrigido um encerramento ao carregar estados do GBA. A leitura do cartucho e a temporização voltam a usar os dados da partida restaurada.
- Ferramentas de desenvolvimento do R36S agora comparam cenas salvas, detalham travamentos e permitem treinar a otimização com quatro jogos na mesma versão.
- Corrigida a falha ao criar e reabrir personagens nas traduções brasileiras de Zelda A Link to the Past & Four Swords e The Minish Cap.
- Ajustada a busca de instruções Thumb no GBA para reduzir acessos ao cache durante a emulação no R36S.
- EEPROM de 8 KiB reconhecida pelo código do cartucho e pela assinatura do DMA mesmo sem a string na ROM traduzida, janela EEPROM em todo o endereço do jogo, arquivo .sav criado já no primeiro save periódico e pasta reserva automática se a pasta da ROM estiver somente-leitura no R36S, com aviso na tela.
- Áudio sem chiado de aliasing: filtro passa-baixa na saída igual ao do hardware, reduzindo o chiado do DirectSound (Metroid Fusion) sem baixar o volume.
- Desempenho: leitura de dados por tabela de páginas e decodificação Thumb por tabela de classes — acesso misto a memória bem mais barato nos jogos lentos, sem mudar ciclos nem imagem.
- Correções do teste da 0.19.5: sombra semitransparente não pinta sobre o personagem (Harry Potter), save periódico recolhido sem travar nem reverter a bateria, opções do menu salvando com destino reserva, controles touch só no Android ou com --touch, e áudio tocando também em 2x/4x.
- README público limpo, sem instruções internas de desenvolvimento.
- Navegador baixa a capa do jogo automaticamente (só o título é consultado; dá pra desligar em Sistema → Baixar capas ou com F3), com cache local.
- Menu: o escopo global vira o padrão persistente e tela/filtros salvam de verdade, sem o arquivo por jogo antigo sobrescrever na abertura.

## 0.19.5 — 2026-12-19

- Desempenho nos jogos lentos: busca de instruções Thumb em ROM e acessos à memória interna mais baratos, sem mudar ciclos nem imagem.
- Vídeo mais rápido em cena com janela e muitos sprites (tipo The Hobbit): camadas escondidas pela janela nem são compostas e os sprites são agrupados por linha.
- Organização interna: o frontend foi dividido em módulos (SDL, canvas, controles, menu e sessão), sem mudar comportamento.

## 0.19.4 — 2026-12-19

- Android (experimental, rumo à 0.20): port com controles touch nas laterais fora da tela do jogo, skins com temas prontos e PNGs próprios editáveis, pasta de ROMs pelo seletor oficial (SAF) com saves portáveis e importação .srm, e abertura de ROMs .7z sem depender de comando externo — erro ao abrir não fecha mais o app.
- Carregar estado ao iniciar o jogo (opção na aba Jogo, ligada por padrão, nunca no hardcore) e atalhos Select+R1 salva / Select+L1 carrega o savestate.
- Segurar R2 acelera pra velocidade escolhida no menu e soltar volta ao normal; Select+R2 fixa ou desfixa a velocidade aumentada.
- No R36S a opção Trocar de jogo some do menu — quem escolhe o jogo é o EmulationStation; PC, Android e Windows mantêm a opção.
- Corrigida a caixa de diálogo atrás dos personagens (Harry Potter): o compositor de janelas agora guarda todas as camadas por pixel.
- Corrigido o save do Zelda Minish Cap: EEPROM de 8 KiB reconhecida mesmo em ROM traduzida expandida, e .sav preenchido até 128 KiB é aproveitado sem apagar nada.
- Áudio sem estourar no Metroid Fusion: mixagem no domínio do hardware com limitador suave, sem baixar o volume normal.
- Corrigidos som repetindo/agarrado e chiado e a linha roxa no fim da tela (Senhor dos Anéis) em cenas pesadas com DMA/descompressão longos.
- Desempenho: vídeo com janela/transparência muito mais rápido (introduções e diálogos), sem mudar a imagem; áudio acompanha sem picotar quando o FPS cai.
- LOG de desempenho agora registra também bateria, temperatura e frequência da CPU do aparelho, pra cruzar com FPS e underruns de áudio.

## 0.19.3 — 2026-12-18

- Lista de cheats no menu: na aba Jogo, A em Cheats abre a lista com todos os nomes e marca nos ligados — cima/baixo escolhe com rolagem, A liga/desliga e B volta. Backup do save antes do primeiro cheat, persistência por jogo e bloqueio no modo hardcore continuam valendo.

## 0.19.2 — 2026-12-18

- Navegador de ROMs interno: abrir sem ROM cai na lista de jogos, com pastas, recentes, favoritos, busca por nome e capa local; pelo menu dá pra trocar de jogo sem sair do emulador.
- Versão Windows: zip portátil com a SDL2.dll junto — extrair e abrir o capixaba-emu.exe, sem instalar nada; saves e ajustes continuam ao lado da ROM.
- AppImage Linux: um arquivo único com SDL2 embutida pra rodar em qualquer distro sem instalar; banco de cheats vai dentro e os ajustes ficam na pasta do usuário.
- Release pública limpa: só a execução normal no menu do Arch-R (frameskip configurável no menu interno), sem opções de diagnóstico ou treinamento; essas ficam no pacote de desenvolvimento gerado no PC, com Normal, PGO (.profraw) e LOG (.csv) separados.
- Releases automáticas agora geram R36S, PC Linux, AppImage e Windows de uma vez ao enviar a tag da versão.

## 0.19.1 — 2026-12-18

- Rewind: segure R3 (ou Backspace no teclado) pra voltar no tempo; intervalo de captura ajustável na aba Controles, anel de estados só em memória (até 24 MiB) e sem tocar no save do jogo.
- Modo hardcore (aba Jogo): bloqueia carregar savestate, cheats, rewind e câmera lenta; entrar ou sair só reiniciando o jogo, com confirmação. Fica salvo por jogo e vem desligado por padrão.
- Câmera lenta 0,5× na velocidade (fora do hardcore), e selo de integridade do savestate mais rápido — estados antigos continuam carregando.
- Banco de cheats agora vem gerado nos pacotes: 1853 jogos e 18072 cheats (GBA, GB e GBC) convertidos do libretro-database (CC BY-SA 4.0), casados por código do cartucho, CRC32 ou nome do arquivo — é só abrir o jogo e ligar na aba Jogo.

## 0.19.0 — 2026-12-17

- Menu de áudio completo: volume, mudo, mono ou estéreo e latência alvo da fila de som, persistentes por jogo ou no global — latência menor responde mais rápido, maior evita cortes em cena pesada.
- Banco de cheats estilo libretro: pasta cheats/ com índice leve e um arquivo por jogo, casado por código do cartucho, CRC32 da ROM ou nome do arquivo, com nomes legíveis no menu. Gere o banco dos .cht do libretro-database com scripts/converter-cheats.py (CC BY-SA 4.0, atribuição em cheats/LICENCA.txt).
- Cheats ligados agora persistem por jogo, e antes de ligar o primeiro cheat da sessão o save é copiado para .sav.antes-cheat como proteção. O arquivo .cheats manual ao lado da ROM continua valendo e sobrescreve o banco.

## 0.18.8 — 2026-12-17

- Corrigida a importação do save do RetroArch (.srm) no R36S: o cartão em exFAT não tem hard link e a importação falhava; agora ela usa reserva exclusiva e rename atômico, mantendo todas as proteções — nunca sobrescreve .sav existente e nunca altera o .srm original.

## 0.18.7 — 2026-12-17

- Corrigido o ID do chip Flash de 64 KiB (Panasonic 0x32/0x1B): jogos FLASH512 como Sword of Mana rejeitavam o save importado do RetroArch e mostravam só novo jogo; agora o save carrega normalmente.

## 0.18.6 — 2026-12-17

- Importação do save do RetroArch (.srm) agora aceita arquivo preenchido até 128 KiB num chip menor, extraindo só o tamanho do cartucho quando o excedente é só preenchimento — o save original nunca é alterado.

## 0.18.5 — 2026-12-17

- Menu de pausa novo em abas Vídeo, Áudio, Controles, Jogo e Sistema, com fonte nova com minúsculas e acentos; L/R troca de aba e as setas ajustam.
- Menu de vídeo completo: escala inteira, preencher, original ou esticar, posição vertical, suavização nearest ou bilinear, filtro LCD e scanlines com intensidade, correção de cor GBA/GBC, saturação, brilho, contraste e gamma.
- Ajustes agora persistem: por jogo em arquivo .cfg ao lado da ROM ou no global ao lado do executável, conforme a aba Sistema.
- Save do RetroArch (.srm) é importado automaticamente quando ainda não há .sav, com proteção: nunca sobrescreve save existente, nunca altera o .srm original e só aceita tamanho compatível com o cartucho.

## 0.18.4 — 2026-12-16

- Desempenho: busca de instruções e acessos à IWRAM/ROM mais rápidos e sprites/fundos comuns desenhados por trechos de tile, sem mudar precisão, ciclos nem imagem.
- Build do R36S sem stub manual: o script gera a libSDL2 de linkedição sozinho, então cargo clean não quebra mais a compilação cruzada.
- Releases automáticas no GitHub: ao enviar uma tag de versão, os pacotes do R36S e do PC Linux são montados e publicados com as novidades e SHA-256.

## 0.18.3 — 2026-12-16

- Corrigida a inicialização pelo menu do Arch-R. O instalador cria os atalhos que o runemu.sh usa para o modo normal, frameskip automático e treinamento PGO.
- O instalador avisa se o comando 7z estiver ausente e preserva inicializadores de outros programas.

## 0.18.2 — 2026-12-16

- O EmulationStation do Arch-R agora oferece Treinamento PGO para GB, GBC e GBA. Escolha um jogo por vez e volte ao menu ao sair.
- O treinamento usa cópias separadas dos jogos e grava um perfil por sessão, preservando os saves e estados da biblioteca.

## 0.18.1 — 2026-12-16

- O emulador compensa pequenos atrasos entre quadros e reinicia o ritmo ao retomar o jogo ou carregar um estado.
- O frameskip automático considera o tempo de apresentação da imagem e adapta os saltos ao atraso acumulado.
- O áudio acumula uma pequena reserva antes de começar ou retomar a reprodução.
- O GBA desenha fundos por blocos de pixels e reutiliza a lista de sprites em cada linha.
- Adicionado suporte experimental a compilações otimizadas por perfil de uso (PGO) no PC e no R36S.

## 0.18.0 — 2026-12-16

- O diagnóstico de GBA agora mostra acessos por região, buscas ARM e Thumb e acertos do cache de instruções.
- Cópias em bloco da BIOS calculam os ciclos de memória sem percorrer os dados duas vezes.
- Leituras em sequência na ROM e na RAM reutilizam a mesma verificação de endereço durante a busca de instruções.
- Corrigida a execução de instruções antigas após a limpeza de RAM pela BIOS. A entrada de interrupções também evita verificações repetidas.

## 0.17.0 — 2026-12-16

- Organização interna: cores GB/GBC e GBA divididos em módulos (CPU, barramento, PPU, áudio, DMA) para facilitar a manutenção, sem mudança de comportamento.

## 0.16.0 — 2026-12-16

- Correção: no Game Boy clássico, o sprite mais à esquerda agora fica na frente como no hardware.
- Correção: reconectar o controle funciona — ao remover, botões e eixos são zerados e o próximo controle abre normalmente.
- Áudio mais suave: a correção de deriva agora reamostra no máximo 0,5% em vez de descartar amostras, e fila gigante limpa sem punir o bloco novo.
- Save periódico gravado em outra thread, sem engasgar o jogo no cartão SD; atomicidade e backup mantidos.
- Desempenho: salvar/carregar estado não recalcula mais o hash da ROM inteira, CRC do .zip por tabela e ROM .zip/.7z descompactada só em memória, sem pasta temporária.
- ROM compartilhada sem cópias ao reiniciar e buffers de áudio reutilizados entre quadros.
- Repositório: LICENSE MIT, instalador do Arch-R em scripts/ e CI com testes, clippy e build ARM64.

## 0.15.0 — 2026-12-16

- Desempenho: acessos de dados à ROM e à RAM fundidos num caminho só, sem mudar a cobrança de ciclos.
- Novo frameskip opcional (menu ou --frameskip auto|0|1|2): pula só a renderização quando atrasado, mantendo velocidade e som; desligado por padrão.
- Agora abre jogos em .zip e .7z: a ROM é extraída temporariamente e os saves ficam ao lado do arquivo compactado.

## 0.14.0 — 2026-12-16

- Desempenho no R36S: cache de instruções pré-decodificadas e execução em blocos, com invalidação segura quando o jogo escreve código na RAM.
- Loops de espera (HALT e desvio pra si mesmo) agora pulam ciclos sem atrasar interrupções nem timers.
- Acessos à memória especializados por região e cópia em bloco no CpuSet/CpuFastSet, com a mesma cobrança de ciclos.
- Sprites parseados uma vez por mudança de OAM e caminho rápido pra sprite comum.
- Relatório de desempenho separa CPU, barramento e interrupções; sem --perf-log o profiler não custa nada.

## 0.13.0 — 2026-12-15

- O relatório de desempenho do R36S detalha o custo de emulação, vídeo, timers, DMA, som e apresentação da imagem, com FPS reais por bloco.
- Otimizamos os timers do GBA, a execução de instruções ARM e Thumb e o acesso à memória.
- Cenas sem janelas ou transparências agora compõem apenas a camada visível.
- Adicionamos um perfil de compilação para o Cortex-A35 do R36S.

## 0.12.0 — 2026-12-16

- Desempenho no R36S: a imagem do jogo agora é escalada pela GPU (textura em tamanho nativo), sem escala por software a cada quadro.
- Menu de pausa mais leve: a tela do menu só é redesenhada quando algo muda.
- PPU do GBA otimizado: parâmetros lidos uma vez por linha, cache de tiles e caminho rápido sem janelas/transparências.
- Áudio agrupado em blocos, reduzindo o custo por instrução sem mudar a contagem de amostras.

## 0.11.0 — 2026-12-16

- Diagnóstico mede só o tempo de emulação e aperta Start/A sozinho pra passar de telas de título.
- Estados salvos guardam a temporização completa dos cores; estados antigos continuam legíveis.
- Relógio dos jogos (GBA e MBC3) usa o fuso horário local do sistema.
- Buffer de prefetch da ROM aprimorado: até 8 halfwords, enche nos ciclos livres e o DMA o invalida.

## 0.10.0 — 2026-12-15

- O diagnóstico do GBA usa a instrução já lida e mantém o histórico sem deslocar a fila a cada passo. A coleta não altera mais a temporização da CPU.
- A compilação de desenvolvimento agora inclui otimizações. O comando diag respeita a quantidade exata de quadros e informa a velocidade medida.

## 0.9.0 — 2026-12-15

- Prefetch de instruções da ROM (WAITCNT) implementado: código sequencial em ROM fica mais rápido e fiel ao hardware quando o jogo habilita o buffer.

## 0.8.0 — 2026-12-15

- Relógio em tempo real (GPIO RTC) nos jogos de GBA que usam, como Pokémon Ruby, Sapphire e Emerald: data e hora do sistema, alarme e persistência no estado salvo.

## 0.7.0 — 2026-12-15

- PSG fiel: envelope, length, sweep, duty, canal wave com dois bancos e ruído com clock real, com frame sequencer de 512 Hz

## 0.6.0 — 2026-12-15

- Temporização do GBA mais fiel: waitstates do WAITCNT, custo por região de memória e DMA ocupando o barramento enquanto transfere.
- Gráficos do GBA revisados: limite de sprites por linha como no hardware e transparências corretas quando uma janela esconde a camada de cima.
- Sincronização de áudio e vídeo melhorada, com correção automática de deriva conforme a fila de áudio.
- Log de desempenho mais completo: tempo real do quadro, travamentos, memória do processo e fila de áudio.
- GB/GBC mais precisos: timer por borda do DIV (com os glitches de escrita), bug do HALT e quirks de áudio do hardware.
- Desempenho: leituras de memória e paleta de cores otimizadas no GBA.

## 0.5.0 — 2026-12-15

- Ao carregar um estado antigo pelo menu ou por F8, o emulador mantém o save atual do cartucho.
- O emulador guarda uma cópia do save anterior. No menu de pausa, escolha **Restaurar backup** e confirme para voltar a essa cópia e reiniciar o jogo.
- Se o save estiver ausente ou tiver tamanho inválido, o emulador tenta recuperar o backup na abertura.
- Os novos estados de GB, GBC e GBA identificam a ROM e verificam a integridade dos dados antes de carregar.
- Melhoramos a leitura e a gravação de cartuchos GBA com EEPROM de 512 bytes e 8 KiB.
- Agora você pode ativar e desativar cheats de RAM por jogo no menu de pausa. O suporte inclui códigos simples de GameShark no GB e GBC e escritas diretas no GBA.
- A versão aparece no menu de pausa e no comando `--version`.

## 0.4.0 — 2026-12-15

- Corrigimos o travamento de Dragon Ball Z — The Legacy of Goku II nos créditos iniciais e a sobreposição de prédios em Batman — Vengeance.
- Melhoramos a temporização no modo de velocidade dupla do GBC e a retomada de transferências HDMA.
- Aprimoramos a restauração dos estados de GBA, a geração de áudio a 44,1 kHz e o uso de memória durante os testes de desempenho.
