# Licenças na App Store

Levantamento técnico de 25/12/2026, não é parecer jurídico. As peças do motor são as mesmas do Android; lá está a
[tabela completa](../../android/store/licencas.md). Aqui, só o que muda na loja da Apple.

## Resposta curta

Tudo que o Gume usa permite distribuição na App Store. A única peça que exige cuidado é o **FFmpeg (LGPL 2.1)**. Há um ponto
em que não existe resposta oficial, explicado abaixo: **o risco é baixo, mas não é zero**.

## Como o FFmpeg entra

- Compilado sem `--enable-gpl` nem `--enable-nonfree`, sem alterações, com versão e SHA-256 fixos (`crates/media/setup`).
- No iPhone e iPad, cinco *frameworks* separados (`avcodec.framework` etc.). No Mac, cinco arquivos `.dylib`. Nunca misturado ao programa.
- O app mostra o aviso, o texto da LGPL e o link do código em Sobre (iPhone e iPad) e em Licences (Mac).

## O que a LGPL pede, seção 6, e como atendemos

| Exigência | Situação |
|---|---|
| Aviso visível de que o app usa a biblioteca, com o texto da licença | Atendido, dentro do app |
| Deixar a pessoa modificar o app para uso próprio e fazer engenharia reversa para depurar isso | O contrato padrão da Apple proíbe as duas coisas, mas [abre exceção](https://www.apple.com/legal/internet-services/itunes/dev/stdeula/) para o que as licenças de componentes abertos permitirem. Além disso, o Gume é MIT |
| Permitir usar uma versão modificada da biblioteca | Pelo código público: qualquer um troca o FFmpeg e recompila (`apps/ios/build-engine.sh`) |
| Dar acesso ao código exato da biblioteca (6a e 6d) | O código exato [está publicado](https://github.com/gume-app/gume/releases/tag/ffmpeg-8.1.3-source), e o `build-engine.sh` diz como é compilado para iPhone e iPad |

## O ponto sem resposta oficial

A seção 10 proíbe pôr **restrições a mais** sobre quem recebe a biblioteca. Na App Store, o app instalado é assinado, e a
pessoa não consegue trocar o FFmpeg *dentro daquela cópia*: precisa recompilar e instalar pela própria conta da Apple. Uns
acham que o código aberto resolve; outros, que não.

O caso conhecido é o do VLC: saiu da loja em janeiro de 2011 a pedido de um dos autores, por causa da **GPL**, que é mais
rígida ([9to5Mac](https://9to5mac.com/2011/01/07/vlc-for-ios-removed-from-the-app-store/)), e
[voltou em 2013](https://news.slashdot.org/story/13/07/18/1943202/vlc-for-ios-returns-on-july-19-rewritten-and-fully-open-sourced).
O assunto também aparece no próprio FFmpeg ([discussão de 2012](https://ffmpeg.org/pipermail/ffmpeg-trac/2012-April/006325.html)).
O FFmpeg publica uma [lista de cuidados](https://ffmpeg.org/legal.html), que seguimos.

Para reduzir o risco:

1. Publicar o código do FFmpeg antes do primeiro envio: feito.
2. Manter o contrato padrão da Apple, que já traz a exceção. Não escrever um próprio.
3. Manter público o código exato de cada versão enviada.

Se um dia houver reclamação, há saída: usar só os decodificadores da Apple no iPhone, iPad e Mac.

## Outras peças

- **Fontes**: a Inter (SIL OFL) vai no app. As demais são do sistema.
- **Ícones da tela**: no iPhone e iPad são os SF Symbols da Apple, permitidos em apps para sistemas dela, mas não no ícone nem no logotipo.
- **Bibliotecas Rust**: 101, todas permissivas, listadas em `Rust-libraries-LICENSE.txt`. Refaça com `apps/ios/tools/rust-licences.py` quando o `Cargo.lock` mudar.
- **Modelos** (Whisper e MODNet): baixados pela pessoa; MIT e Apache 2.0.

## Patentes de vídeo

O H.264 e o HEVC exportados saem do codificador da Apple (VideoToolbox). Ler vídeos e gravar AAC é com o FFmpeg, então vale o
mesmo que está nas [notas do Android](../../android/store/licencas.md).
