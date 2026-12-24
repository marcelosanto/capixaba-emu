# Capixaba Pocket Arcade • edição de demonstração

Quatro minijogos independentes de GBA para o RetroNox. Extraia o arquivo ZIP antes de escolher a pasta ROMs. Cada jogo tem uma fase curta, sem áudio nem salvamento permanente. Pressione **Start** para reiniciar ou **A** para repetir ao terminar.

| Jogo | Como jogar | Objetivo |
| --- | --- | --- |
| Pixel Kingdom | Use esquerda e direita para se posicionar. Pule com A ou cima. | Pegue oito cristais e salte sobre os guardas. |
| Star Dash | Mova a nave com o direcional. Segure A para atirar. | Derrube oito invasores antes que atravessem a tela. |
| Retro Racing | Toque esquerda ou direita para mudar de faixa. Segure A para acelerar. | Ultrapasse oito carros sem bater. |
| Crystal Blocks | Mova o cursor com o direcional. A inverte a peça selecionada e as vizinhas em cruz. | Apague todas as peças. A barra registra jogadas até oito. |

## Arquivos

- ROMs contém os quatro arquivos .gba, com 128 KiB cada. O cabeçalho inclui os oito bytes de identificação usados pelo RetroNox. O pacote foi feito para emulação sem BIOS oficial. Não é destinado a cartuchos físicos.
- Capas/gba contém as ilustrações quadradas em PNG. A partir da versão 0.20.4, mantenha os quatro PNGs da pasta ROMs ao lado dos jogos para exibir as capas automaticamente.
- Fontes contém a lógica ARM em C, o gerador de arte, o script de compilação e o teste para o núcleo Rust. Nenhum arquivo comercial de jogo é necessário.

## Android

Extraia o ZIP. Copie a pasta ROMs para uma subpasta de Download no Android. No RetroNox, toque em Escolher pasta de jogos e conceda acesso à subpasta. No Android Emulator também é possível arrastar os quatro .gba e os quatro .png para a janela e movê-los de Download para uma pasta própria pelo app Arquivos.

## Reconstrução a partir do projeto

Use Python 3 com Pillow e a fonte DejaVu Sans Mono Bold instalada, Clang com alvo ARM e LLD. Na raiz do projeto, execute:

```sh
python3 homebrew/build.py
cargo run --release --example pocket_arcade
```

O primeiro comando cria dist/PocketArcade. O segundo testa a identificação, a inicialização, a entrada de botões e o reinício das quatro ROMs. As imagens em Teste são quadros gerados pelo núcleo Rust no computador.
