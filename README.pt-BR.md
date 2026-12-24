<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="brand/marks/symbol-light.svg">
    <img src="brand/marks/symbol-dark.svg" alt="" width="88">
  </picture>
</p>

<h1 align="center">OpenCut</h1>

<p align="center">
  Um editor de vídeo gratuito e de código aberto para Windows, macOS, Linux e Android.<br>
  Sem conta, sem marca d'água, e seus vídeos ficam no seu aparelho.
</p>

<p align="center">
  <a href="https://st3rbenk.github.io/OpenCut/"><strong>Baixar</strong></a> ·
  <a href="https://github.com/St3rbenK/OpenCut/releases">Todas as versões</a> ·
  <a href="https://github.com/St3rbenK/OpenCut/issues">Relatar um problema</a> ·
  <a href="README.md">English</a>
</p>

![O editor do OpenCut, com a biblioteca, a prévia, os ajustes e a linha do tempo](apps/desktop/packaging/windows/store/listing/1-editor-dark.png)

## Baixar

A [página de download](https://st3rbenk.github.io/OpenCut/) tem sempre os arquivos mais novos.

| Sistema | Precisa de | Arquivo |
| --- | --- | --- |
| Windows | Windows 10 ou 11, 64 bits | `…-setup.exe` ou o `.zip` portátil |
| macOS | macOS 11 ou mais novo, Apple Silicon ou Intel | `.dmg` |
| Linux | 64 bits, glibc 2.35 ou mais nova, Vulkan | `.tar.gz` |
| Android (prévia) | Android 10 ou mais novo | `.apk` |

Os arquivos ainda não são assinados pela Apple nem pela Microsoft, então o sistema pode mostrar um
aviso na primeira vez. A página explica como abrir.

## O que ele faz

- **Linha do tempo** com quantas faixas de vídeo, foto, texto e áudio você precisar: cortar, aparar, arrastar, encaixar, mover vários clipes de uma vez e desfazer.
- **Legendas automáticas** em 30 idiomas, feitas no seu computador, com visuais prontos e destaque da palavra falada.
- **Visual**: 13 efeitos, 21 filtros, máscaras, recorte, modos de mistura, 11 transições e remoção de fundo verde ou azul.
- **Movimento**: quadros-chave, animações de entrada, saída e repetição, velocidade de 0,25× a 4×, vídeo ao contrário e quadro congelado.
- **Som**: redução de ruído, volume uniforme, equalizador, efeitos de voz, fades, narração e música que abaixa quando alguém fala.
- **Exportação** em MP4 até 4K, GIF, só o áudio ou uma imagem.

O app para Android é uma prévia e ainda não tem tudo isso: veja [o README dele](apps/android/README.md).
A interface dos aplicativos está em inglês.

## Privacidade

A edição, as legendas e a exportação acontecem no seu aparelho. O app só usa a internet para procurar
versões novas e baixar o que você pedir, como um modelo de voz. Leia a
[página de privacidade](https://st3rbenk.github.io/OpenCut/privacidade.html).

## Contribuir

Achou um problema ou tem uma ideia? [Abra uma questão](https://github.com/St3rbenK/OpenCut/issues).
Para uma mudança maior, abra a questão antes de escrever o código. Para um problema de segurança, use um
[relato privado](https://github.com/St3rbenK/OpenCut/security/advisories/new). As instruções para
compilar estão no [README em inglês](README.md#how-it-is-built).

## Licença

[MIT](LICENSE). Este é um projeto independente. Ele começou a partir do código do
[OpenCut-app/OpenCut](https://github.com/OpenCut-app/OpenCut), também MIT, e não é ligado a ele.
O FFmpeg é incluído sob a LGPL 2.1.
