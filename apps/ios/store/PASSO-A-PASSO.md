# Do zero à App Store

Para o dono da conta. Conferido nas páginas da Apple em 25/12/2026; os nomes dos menus podem mudar. **(Só você)** marca o
que ninguém pode fazer no seu lugar. As decisões estão em [PLANO.md](PLANO.md).

## Antes de pagar

- [x] Identificador definitivo: `app.gume.studio`, o mesmo do Google Play.
- [ ] Escolher **conta de pessoa ou de empresa**.
- [x] Código-fonte do FFmpeg [publicado](https://github.com/gume-app/gume/releases/tag/ffmpeg-8.1.3-source).
- [ ] Autorizar a publicação da **política de privacidade**.
- [ ] Separar um **vídeo seu**, para as capturas de tela.

## 1. Inscrição na Apple **(Só você)**

1. Ligue a verificação em duas etapas da sua Conta Apple.
2. Em [developer.apple.com/programs/enroll](https://developer.apple.com/programs/enroll/), siga a inscrição. São **US$ 99 por ano**, e a
   mesma taxa cobre iPhone, iPad e Mac.
   - **Pessoa**: use o nome legal, que aparecerá como vendedor. Caixa postal não serve como endereço.
   - **Empresa**: precisa de número D-U-N-S, site público, e-mail no domínio da empresa e poder para assinar por ela.
3. Leia e aceite os contratos. O contrato de apps pagos não é necessário para um app grátis
   ([Apple](https://developer.apple.com/help/app-store-connect/manage-agreements/sign-and-update-agreements/)).

## 2. Registrar o app **(Só você)**

1. Em [Certificates, Identifiers & Profiles](https://developer.apple.com/account/resources), crie um **App ID** com o identificador
   escolhido, para iOS e macOS. Não marque nenhum recurso extra.
2. No [App Store Connect](https://appstoreconnect.apple.com), **Apps > + > Novo app**. Marque iOS e macOS, idioma Português (Brasil), o
   identificador e um SKU qualquer, como `gume`.
3. Se o nome "Gume" estiver ocupado, use "Gume: Editor de vídeo".

**A partir do primeiro envio o identificador não muda mais.**

## 3. Certificados **(Só você decide onde ficam)**

O Xcode cria e renova os do iPhone e iPad sozinho. No Mac são dois: **Apple Distribution** e **Mac Installer Distribution**. Eles
ficam no aplicativo Acesso às Chaves.

Guarde uma cópia (`.p12`) e a senha num gerenciador de senhas. **Não mande nenhum dos dois em conversa nem os ponha no GitHub** sem
decidir isso antes: quem os tem publica no seu nome.

## 4. Enviar o iPhone e o iPad

Precisa de um Mac com Xcode 26 ou 27; de abril de 2027 em diante, só o 27, que não roda em Mac com Intel. Há dois caminhos:

- **Pelo GitHub**, que tem o Xcode 27: peça para eu preparar o envio. Ele precisa de uma chave da API do App Store Connect, guardada nos
  segredos do repositório, que só você cria.
- **Num Mac com Xcode**: em `apps/ios/Gume.xcconfig`, ponha as dez letras da sua equipe em `DEVELOPMENT_TEAM`. Depois:

```sh
apps/ios/build-engine.sh iphoneos
open apps/ios/Gume.xcodeproj
```

No Xcode, escolha **Any iOS Device**, **Product > Archive** e **Distribute App > App Store Connect**.

`CURRENT_PROJECT_VERSION` tem de subir a cada envio, mesmo de teste.

## 5. Enviar o Mac

`apps/desktop/packaging/macos/store/package.sh` monta o app para os dois processadores, assina e gera o `.pkg`. O começo do arquivo
diz quais variáveis preencher. O `.pkg` vai pelo aplicativo **Transporter**, da Apple.

## 6. Testar de verdade, com o TestFlight

Instale o **TestFlight** no iPhone e entre como testador interno. O simulador não mostra tudo. Confira:

- [ ] Importar um vídeo gravado pelo próprio iPhone (HEVC, HDR, câmera lenta) e uma foto HEIC
- [ ] Prévia fluida e aparelho sem esquentar demais, num vídeo de 5 minutos
- [ ] Gravar narração, com e sem fone
- [ ] Gerar legendas e remover fundo
- [ ] Exportar em 1080p e em 4K, e achar o vídeo no Fotos
- [ ] Receber uma ligação durante a edição e durante a exportação
- [ ] Fechar o app e reabrir o projeto; instalar uma versão nova por cima e reabrir
- [ ] No Mac: narração, download do modelo de legendas, arquivo num disco externo, arrastar do Finder

## 7. Preencher a página

1. Textos e capturas: [listing.md](listing.md).
2. Privacidade, idade, criptografia e notas da revisão: [conteudo.md](conteudo.md).
3. Países: todos, menos a França, se você escolher essa saída.
4. Preço: grátis.

## 8. Enviar para revisão **(Só você)**

Escolha a versão enviada, **Adicionar para revisão** e **Enviar**. Marque "lançar manualmente" se quiser escolher o dia. Se recusarem, a
resposta vem no próprio App Store Connect; me mande o texto e eu preparo a correção.

## Se a taxa não for renovada

O app sai da loja no vencimento, mas continua funcionando para quem já instalou
([Apple](https://developer.apple.com/support/renewal/)).
