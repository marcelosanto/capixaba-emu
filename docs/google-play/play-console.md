# RetroNox • Preparação de 23/12/2026

[Play Console](https://play.google.com/console/u/0/developers/7589553657665666931/app/4974571094706055418/app-dashboard) • Capixaba Apps & Games • br.com.capixabaapps.retronox • gratuito • pt-BR

## Ficha

Use o nome RetroNox e os dois textos da pasta pt-BR. O recurso gráfico é retronox-1024x500.png e o ícone está em packaging/retronox-play.png no projeto. A arte promocional foi gerada com IA. Indique essa origem se o Console solicitar. Confira a [política de privacidade](https://marcelosanto.github.io/privacidade-retronox.html).

Para as capturas, abra o RetroNox num aparelho com ADB autorizado e execute `sh scripts/capturar-play.sh` na raiz. Prefira 1080 × 1920. Prepare uma biblioteca com jogos próprios ou com permissão de divulgação. Evite capas comerciais, nomes pessoais, caminhos e notificações. Confira cada PNG antes de enviar. A pasta dist/capturas-play recebe uma sessão nova por execução.

## Segurança dos dados • rascunho salvo

- Sem conta própria ou externa. A comunicação de capas usa HTTPS. O aplicativo guarda localmente configurações, favoritos, histórico e progresso.
- As capas são buscadas automaticamente para as ROMs da biblioteca. O catálogo e as imagens usam raw.githubusercontent.com e thumbnails.libretro.com. Os servidores podem receber IP, plataforma e nomes derivados dos arquivos. Os pedidos não incluem os bytes dos jogos nem o progresso.
- Como medida conservadora, marcamos Interações no app, coleta e compartilhamento para funcionalidade, sem opção de desativar no app e sem garantia de processamento efêmero. O termo digitado é filtrado localmente em src/frontend/covers.rs. A imagem solicitada pode revelar o resultado.
- Antes de enviar, revisar a classificação de nomes de arquivos e o uso do IP pelos destinatários, inclusive se identificam o dispositivo ou inferem localização. Não presumir retenção, exclusão automática nem isenção de compartilhamento. A pergunta opcional sobre pedidos de exclusão ficou pendente.

## IARC • rascunho parcial

Contato spacebr25@gmail.com. Categoria Todos os Outros Tipos de Aplicações. Sem conteúdo classificável integrado ou comunicação entre usuários. As capas externas justificam declarar conteúdo online e possibilidade de imagens de combate. A finalidade principal é emulação. Conferir se o catálogo acessível inclui imagens sangrentas, referências escritas e demais temas antes de concluir. Não há classificação atribuída neste roteiro.

## Teste interno • ainda não executado

1. Obter o AAB assinado do [artefato retronox-play](https://github.com/marcelosanto/capixaba-emu/actions/runs/51401905474/artifacts/17692097654). Conferir pacote, versão 0.20.3 e código no Console. Selecionar a faixa interna e os testadores autorizados.
2. Em um Android arm64 compatível, usar uma conta inscrita pelo link de teste. Instalar pela Play Store em perfil limpo. Não remover uma instalação com progresso para testar.
3. Registrar aparelho, Android, versão, origem e datas com `adb shell dumpsys package br.com.capixabaapps.retronox | grep -E 'versionCode=|versionName=|firstInstallTime|lastUpdateTime|installerPackageName'`. Conferir com.android.vending e a faixa no Console.
4. Autorizar uma pasta, abrir uma ROM própria, marcar favorito, mudar um controle e gravar progresso no jogo e em um estado. Fechar e reabrir. Verificar os dois salvamentos separadamente.
5. Disponibilizar outra versão assinada de código maior na mesma faixa. Atualizar pela loja sem limpar dados. Verificar código maior, mesma instalação inicial, nova data de atualização, autorização da pasta, favorito, controle, save e estado. Registrar aprovação ou falha de cada item.

## Distribuição desktop

[Release v0.20.3](https://github.com/marcelosanto/capixaba-emu/releases/tag/v0.20.3). Em dist/retronox-0.20.3, execute `sha256sum -c SHA256SUMS`. No Linux x86_64, dê permissão de execução ao AppImage e abra-o. No Windows x64, extraia o ZIP inteiro e abra capixaba-emu.exe na pasta extraída. Valide o seletor nativo de pastas e a reabertura da biblioteca em cada sistema.

## Referências do Google Play

[Recursos gráficos](https://support.google.com/googleplay/android-developer/answer/9866151?hl=pt-BR) • [Dados](https://support.google.com/googleplay/android-developer/answer/10787469?hl=pt-BR) • [Classificação](https://support.google.com/googleplay/android-developer/answer/9898843?hl=pt-BR) • [Testes](https://support.google.com/googleplay/android-developer/answer/9845334?hl=pt-BR)
