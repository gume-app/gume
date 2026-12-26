# Gume para iPhone, iPad e Mac App Store: o plano

Situação em 25/12/2026.

## O caminho escolhido

O motor em Rust é o mesmo do Android (`crates/editor` e `crates/media`), com os mesmos comandos. Só a tela é nova, em
SwiftUI, do iOS 16 em diante. No Mac, a loja recebe o app atual (`apps/desktop`) compilado com `mac-store`.

| Etapa | Situação |
|---|---|
| 1. Motor no iOS: abrir, prévia, som, legendas, exportar com VideoToolbox | Pronto |
| 2. Telas do iPhone, com as funções do Android | Prontas |
| 3. Deitado e iPad | Pronto |
| 4. Mac no sandbox da loja | Pronto |
| 5. Teste nos simuladores de iPhone e iPad | Passou num Mac com o iOS 26.5; automático em `.github/workflows/ios.yml` |
| 6. Textos da loja, privacidade e licenças | Prontos, nesta pasta |
| 7. Teste num iPhone, assinatura e envio | Depois da taxa: [PASSO-A-PASSO.md](PASSO-A-PASSO.md) |

## Decisões que são suas

1. **Identificador do app: decidido**, `app.gume.studio`, o mesmo do Google Play. Depois do primeiro envio não muda mais
   ([Apple](https://developer.apple.com/help/app-store-connect/reference/app-information/app-information/)). Um só serve para iPhone, iPad e Mac.
2. **Conta de pessoa ou de empresa.** Na de pessoa, o seu nome legal aparece como vendedor na loja
   ([Apple](https://developer.apple.com/programs/enroll/)).
3. **França.** O app baixa os modelos por HTTPS com uma biblioteca própria (rustls), não com a da Apple. A Apple pede uma
   declaração a mais [só para distribuir na França](https://developer.apple.com/help/app-store-connect/reference/app-information/export-compliance-documentation-for-encryption/).
   Três saídas: deixar a França de fora, fazer a declaração, ou trocar a biblioteca. Recomendo deixar de fora no começo e trocar depois.
4. **Código-fonte do FFmpeg: feito**, [publicado no GitHub](https://github.com/gume-app/gume/releases/tag/ffmpeg-8.1.3-source), como a licença pede ([licencas.md](licencas.md)).
5. **Publicar a política de privacidade** (`site/privacidade-ios.html`). Ela vai ao ar sozinha quando este trabalho entrar no `main`.
6. **Assistente de IA no Mac.** Ficou fora da versão da loja: outro programa não alcança o app dentro do sandbox. Continua na do GitHub.
7. **Xcode neste Mac: feito** (26.6, com o iOS 26.5). Para compilar aqui o app inteiro falta o alvo do Rust para o simulador e o
   código-fonte do FFmpeg, que o `build-engine.sh` baixa.

## Prazo que importa

A partir de **abril de 2027** a Apple só aceita apps de iPhone e iPad feitos com o SDK 27
([regra](https://developer.apple.com/app-store/submitting/)). Este Mac, com Intel, não o roda. O GitHub roda, então o
envio pode sair de lá; o teste automático já usa esse SDK.
