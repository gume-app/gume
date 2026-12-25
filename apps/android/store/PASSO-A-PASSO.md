# Do zero à Play Store

Para o dono da conta. Conferido nas páginas do Google em 24/12/2026; os nomes dos menus são os da ajuda em português e
podem mudar um pouco na tela. **(Só você)** marca o que ninguém pode fazer no seu lugar.

## Antes de começar: o que ainda impede o envio

| Falta | Quem resolve |
|---|---|
| **Android 16 (API 36)**. Desde 31/08/2026 um app novo só é aceito se mirar a API 36; a prorrogação ia até 01/11/2026 ([regra](https://support.google.com/googleplay/android-developer/answer/11926878)). O app mira a 35 | Programação, com o seu OK para baixar uma versão nova do AGP, a ferramenta que monta o app: ele está na 8.7.3 e a API 36 pede no mínimo a [8.9.1](https://developer.android.com/build/releases/about-agp). O SDK 36 já está neste computador, e o Gradle atual (8.11.1) serve. Depois, testar de novo as bordas da tela, o gesto de voltar e telas grandes |
| **Páginas de memória de 16 KB**, exigidas de quem mira o Android 15 ou mais ([regra](https://developer.android.com/guide/practices/page-sizes)). As do FFmpeg foram recompiladas em 24/12/2026 e passam na conferência | Testar num aparelho: abrir, ver e exportar vídeos. O pacote não é montado com bibliotecas antigas |
| **Nome** | **(Só você)** |
| **Ícone próprio**. O atual é o logotipo do OpenCut original e não pode ir à loja com outro nome ([regra](https://support.google.com/googleplay/android-developer/answer/9888374)) | Desenhar outro; você aprova |
| **Política de privacidade publicada** (`site/privacidade-android.html`). O app já leva a ela, em Sobre | Você autoriza publicar |
| **Código-fonte do FFmpeg publicado** junto do app, que a licença dele pede | Você autoriza publicar, veja [licencas.md](licencas.md) |
| **Teste do app reduzido pelo R8**, que só o pacote da loja usa e nunca foi aberto num aparelho | Programação, com `-PopencutShrink=true` |
| **Capturas de tela** | Depois do nome e do ícone, veja [listing.md](listing.md) |

## 1. Decisões suas

1. **Nome.** O OpenCut original já anuncia um app de celular; usar o mesmo nome e ícone convida uma recusa ou reclamação.
   Procure o nome escolhido na Play Store e no INPI. Até 13 letras cabe com ": Editor de vídeo".
2. **Nome do pacote** (`applicationId`), por exemplo `br.com.seunome.editor`. **É para sempre**: não muda nem se reaproveita depois
   ([9859152](https://support.google.com/googleplay/android-developer/answer/9859152)). Evite `app.opencut.android`: sugere o domínio do projeto original.
3. **E-mail de contato**, que fica público.

Os dois primeiros ficam em `apps/android/gradle.properties` (`opencutAppName` e `opencutAppId`). O resto da troca está no fim desta página.

## 2. Conta **(Só você)**

1. Entre em [play.google.com/console](https://play.google.com/console). Na **Página inicial**, resolva as verificações pendentes: documento de identidade, e-mail e telefone.
2. Conta pessoal nova: confirme que tem um Android de verdade, pelo app Play Console no celular. O Google diz que leva menos de um minuto ([14316361](https://support.google.com/googleplay/android-developer/answer/14316361)).
3. Ligue a verificação em duas etapas da conta Google.

**Que conta é a sua?** Veja em **Detalhes da conta**. Faz diferença:

| Conta | Teste com 12 pessoas por 14 dias |
|---|---|
| Pessoal, criada **depois** de 13/11/2023 | Obrigatório antes da produção |
| Pessoal, criada antes disso | Não se aplica ([9859152](https://support.google.com/googleplay/android-developer/answer/9859152)) |
| De organização | A regra do Google só fala de contas pessoais ([14151465](https://support.google.com/googleplay/android-developer/answer/14151465)) |

A conta de organização é indicada a empresas e exige número D-U-N-S, gratuito, que pode levar até 30 dias
([13628312](https://support.google.com/googleplay/android-developer/answer/13628312)). Um editor de vídeo não é obrigado a tê-la
([13634885](https://support.google.com/googleplay/android-developer/answer/13634885)). Na pessoal, o Google mostra ao público seu
**nome legal, país e e-mail de desenvolvedor**; na de organização, também o endereço e o telefone.

## 3. Criar o app **(Só você)**

1. **Criar app**.
2. Nome do app; **nome do pacote**, igual ao `opencutAppId`; idioma padrão: Português (Brasil).
3. **App**, não jogo. **Sem custo financeiro**.
4. E-mail de contato.
5. Leia e aceite as declarações: políticas do programa, leis de exportação dos EUA e os termos da assinatura de apps.
6. **Criar app**.

## 4. A chave de upload **(Só você)**

Há duas chaves ([9842756](https://support.google.com/googleplay/android-developer/answer/9842756)). A **de assinatura** fica com o Google, que
a cria: deixe o padrão. A **de upload** é sua e prova que o envio é seu. Se for perdida, o Google troca.

No seu computador, **fora da pasta do projeto**:

```sh
mkdir -p ~/chaves && cd ~/chaves
~/Android/jdk17/bin/keytool -genkeypair -v -keystore upload.jks -alias upload -keyalg RSA -keysize 4096 -validity 10000
```

Ele pergunta uma senha e seu nome. Guarde o arquivo e a senha num gerenciador de senhas e numa cópia fora do computador.
**Não mande a senha em conversa nem ponha a chave no GitHub.** Depois crie `apps/android/keystore.properties`, que o git ignora:

```properties
storeFile=/home/SEU_USUARIO/chaves/upload.jks
storePassword=...
keyAlias=upload
keyPassword=...
```

**Quem já tem o APK do GitHub**:

- **Com outro nome de pacote**, como recomendado: o da loja se instala ao lado, e nada precisa ser desinstalado. Os
  projetos **não passam** de um para o outro: termine ou exporte no antigo antes de removê-lo.
- **Com o mesmo** (`app.opencut.android`): a assinatura é outra, então é preciso desinstalar o antigo antes. Isso **apaga os
  projetos**: exporte o que quiser guardar.

## 5. Gerar o pacote

O app novo vai como **AAB**, não APK. Abra um terminal na pasta do projeto e cole, trocando só o número da versão:

```sh
export JAVA_HOME=~/Android/jdk17 ANDROID_HOME=~/Android/Sdk ANDROID_NDK_HOME=~/Android/Sdk/ndk/27.3.13750724
OPENCUT_VERSION=0.10.1 SKIP_NATIVE=1 apps/android/build-android.sh bundle
```

Ele monta o pacote, confere as páginas de 16 KB e mostra onde ficou o arquivo. Sem a chave, para com um aviso, de propósito.

**A versão tem de subir a cada envio**, também nos testes: 0.10.1, 0.10.2, 0.11.0… O Google recusa um número repetido ou
menor. São sempre três números, cada um até 99; o comando recusa outro formato.

**As bibliotecas** (o motor e o FFmpeg) não ficam no GitHub: `SKIP_NATIVE=1` usa as que já estão em
`apps/android/app/src/main/jniLibs`. Quem mexer no motor (`crates/` ou `apps/android/rust`) precisa compilá-las de novo antes. Sem o
`SKIP_NATIVE=1` o mesmo comando faz isso, num computador com Rust, `cargo-ndk`, `bun` e `nasm`; a lista está no
[README](../README.md).

## 6. Teste interno, primeiro

Até 100 pessoas, escolhidas por e-mail. Pode começar antes de terminar a página da loja
([9845334](https://support.google.com/googleplay/android-developer/answer/9845334)).

1. **Testar e lançar > Teste > Teste interno**, aba **Testadores**, **Criar lista de e-mails**. Ponha o seu e o de uma ou duas pessoas. **Salvar alterações**.
2. **Criar nova versão**. Na parte de assinatura, mantenha a chave gerada pelo Google. **Fazer upload** do AAB. **(Só você)**: a partir daqui o nome do pacote fica fixo.
3. Notas da versão, até 500 caracteres. **Avançar**, leia os avisos, **Iniciar o lançamento**.
4. Copie o link, abra no celular, aceite e instale pela Play Store.
5. Teste de verdade: importar, cortar, gerar legendas, remover fundo, gravar voz, exportar e abrir o vídeo na galeria.

O Google diz que a versão chega em minutos. No primeiro lançamento de um teste, o link pode levar algumas horas.
Leia também o relatório de pré-lançamento, quando houver.

**Atenção**: quem entra no teste interno não recebe o fechado. Antes do passo 9, essas pessoas precisam sair do interno.

## 7. Página da loja

**Aumentar número de usuários > Presença na loja > Páginas de detalhes do app**.

1. Rode `store/check-listing.py --out /tmp/textos` e cole título, descrição curta e completa. Acrescente o inglês em traduções.
2. Envie o ícone, a capa e as capturas ([listing.md](listing.md)).
3. Nas configurações da loja: categoria **Players e editores de vídeo**, tags e contato.

## 8. Conteúdo do app **(Só você confirma)**

**Monitorar e melhorar > Políticas e programas > Conteúdo do app**. Clique em **Iniciar declaração** em cada item e use
[content.md](content.md) e [data-safety.md](data-safety.md). Leia antes de salvar: a responsabilidade pelas respostas é da sua conta.

## 9. Teste fechado: 12 pessoas, 14 dias

Só obrigatório na conta pessoal criada depois de 13/11/2023. O que a [página do Google](https://support.google.com/googleplay/android-developer/answer/14151465) diz:

- No mínimo **12 testadores inscritos**, **sem interrupção, nos 14 dias anteriores** ao pedido. Quem sai e volta recomeça a contagem.
- O Google pode pedir mais teste se faltar gente ou se os testadores não usarem o app.

Como fazer:

1. Chame **15 a 20 pessoas**, para sobrar. Cada uma precisa de conta Google e Android 10 ou mais novo.
2. **Testar e lançar > Teste > Teste fechado > Gerenciar faixa**, aba **Testadores**: lista de e-mails ou Grupo do Google. Preencha o e-mail para comentários.
3. Escolha os países, **Criar nova versão**, envie o AAB (ou **Adicionar da biblioteca**), **Avançar**.
4. Em **Visão geral da publicação**, **Enviar para revisão**. **(Só você)**
5. Aprovado, mande o link. Cada pessoa precisa **aceitar o convite** e instalar.
6. Mande a mensagem: "Fique inscrito por 14 dias seguidos, mesmo que não use todo dia, e me conte o que deu errado".
7. **Anote os comentários e o que mudou**: o formulário seguinte pergunta. Pode enviar versões novas durante o teste.

## 10. Pedir a produção **(Só você)**

No **Painel**, **Solicitar a produção**. São três partes: o teste fechado, o app e a prontidão para produção. Responda com o que
aconteceu de fato. O Google diz que a análise costuma levar **sete dias ou menos**, às vezes mais, e avisa por e-mail.

## 11. Lançar **(Só você)**

1. **Testar e lançar > Produção**: escolha os países e **Criar nova versão**.
2. **Avançar**, confira, salve e **Enviar para revisão** na Visão geral da publicação.
3. Para escolher a hora em que vai ao ar, ligue antes a publicação gerenciada.

O Google fala em revisões de **até sete dias, ou mais em casos excepcionais** ([9859751](https://support.google.com/googleplay/android-developer/answer/9859751)).
A primeira versão vai para todos os países escolhidos: a liberação por porcentagem só existe em atualizações.

## Prazos que o Google informa

| Etapa | Prazo |
|---|---|
| Número D-U-N-S, só para organização | Até 30 dias |
| Teste interno | Minutos; o primeiro link, até algumas horas |
| Teste fechado obrigatório | 14 dias seguidos, no mínimo |
| Análise do pedido de produção | Em geral até 7 dias |
| Revisão do app | Até 7 dias, ou mais em casos excepcionais |

Na conta pessoal nova, só o teste e a análise do pedido somam umas três semanas, sem contar as revisões. Não achei prazo do
Google para a verificação de identidade nas páginas lidas.

## Trocar o nome: a lista

Automático, por `opencutAppName` e `opencutAppId`: nome sob o ícone, nome nas telas inicial e Sobre, nome dos arquivos exportados,
pastas `Movies/`, `Pictures/` e `Music/`, e o pacote na loja. O build recusa um nome que não sirva para pasta.

À mão:

- [ ] Ícone: `res/drawable/ic_launcher_foreground.xml` e `ic_launcher_background.xml`; depois `store/art.py`
- [ ] Capturas de tela
- [ ] `site/privacidade-android.html`: título, os dois cabeçalhos e as aberturas. O Google exige nela o nome do app ou do desenvolvedor da loja; `check-listing.py` acusa se faltar
- [ ] `opencutPrivacyUrl` e `opencutSourceUrl`, no mesmo `gradle.properties`, se o site ou o repositório mudarem de endereço
- [ ] Vídeos já exportados continuam em `Movies/OpenCut`; os novos vão para a pasta nova
- [ ] Página do projeto (`site/index.html`), os README e o nome do APK em `.github/workflows/desktop-release.yml`, se o app sair da marca OpenCut também lá

Deixe como está, pois ninguém vê ou quebraria algo:

- `namespace`, pacote Kotlin `app.opencut.android` e `libopencut.so`: a ligação com o motor Rust depende deles
- `.opencut` e `opencut-project` nos projetos salvos: mudar impediria abrir os antigos e os do computador
- `Theme.OpenCut`, nomes de crates e variáveis `OPENCUT_*`
- **O aviso "Copyright 2026 OpenCut" da licença MIT, também em Sobre: é obrigatório manter**
