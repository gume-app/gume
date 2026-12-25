# Página na loja / Store listing

`{NAME}` é o nome do app: `check-listing.py` troca pelo que estiver em `../gradle.properties` e confere os
limites do Google (30, 80 e 4000 caracteres: [answer/9859152](https://support.google.com/googleplay/android-developer/answer/9859152)).

```sh
apps/android/store/check-listing.py --name "Nome Escolhido" --out /tmp/textos   # confere e grava prontos para colar
apps/android/store/art.py --name "Nome Escolhido"                               # refaz as imagens em art/
```

O nome pode ter até **13** letras com o título abaixo em português e até **16** em inglês. Se for maior, use só `{NAME}`.

Regras seguidas: sem emojis, preço, posição na loja ou "melhor/novo/grátis" no título e na descrição curta, sem
chamadas como "baixe agora" ([9866151](https://support.google.com/googleplay/android-developer/answer/9866151),
[9898842](https://support.google.com/googleplay/android-developer/answer/9898842)); sem marcas de outros apps
([9888072](https://support.google.com/googleplay/android-developer/answer/9888072)).

- **Categoria**: Players e editores de vídeo (*Video Players & Editors*, [9859673](https://support.google.com/googleplay/android-developer/answer/9859673)). Até 5 tags: escolha entre as que o Console sugerir para edição de vídeo.
- **Contato**: um e-mail é obrigatório e fica público ([9859152](https://support.google.com/googleplay/android-developer/answer/9859152)). Só o dono pode escolher.
- **Política de privacidade**: `https://st3rbenk.github.io/OpenCut/privacidade-android.html`, depois de publicá-la. É o `opencutPrivacyUrl` de `../gradle.properties`, para onde o app também leva.

## Português (Brasil), pt-BR

<!-- pt-BR title -->
```text
{NAME}: Editor de vídeo
```

<!-- pt-BR short -->
```text
Corte, legende e finalize vídeos no celular. A edição acontece no aparelho.
```

<!-- pt-BR full -->
```text
{NAME} é um editor de vídeo com várias faixas para o celular. Junte vídeos, fotos e sons, corte, escreva, ajuste as cores e salve o resultado na galeria. Não é preciso criar conta, e o app não mostra anúncios.

LINHA DO TEMPO
• Faixa principal, sobreposições, áudio, textos e legendas
• Dividir, aparar, copiar, duplicar, inverter e congelar um quadro
• Velocidade do clipe, mantendo o tom da voz
• Quadros-chave para posição, zoom, rotação, opacidade e volume
• Desfazer e refazer, e projetos salvos automaticamente

LEGENDAS AUTOMÁTICAS
• O celular ouve a fala e escreve as legendas já no tempo certo
• Português, inglês, espanhol e outros idiomas
• Estilos animados que acompanham cada palavra, localizar e substituir
• Importa e exporta arquivos SRT

IMAGEM
• Filtros, ajustes de cor, efeitos, transições e animações
• Recorte, máscaras, mistura de camadas e tela verde
• Remover fundo: mantém as pessoas e troca o que está atrás por uma cor, um desfoque ou outro vídeo
• Formatos deitado, em pé e quadrado, com fundo desfocado quando o clipe tem outra proporção

SOM
• Música e sons do seu celular, e gravação de narração
• Menos ruído, volume parelho, equalizador e efeitos de voz
• Música que abaixa quando as outras faixas têm som, e marcação das batidas

TEXTOS E FORMAS
• Modelos, contorno, sombra, brilho e animações
• Setas, balões, círculos e outras formas

EXPORTAR
• MP4 de 720p a 4K, ou HEVC nos aparelhos que têm esse recurso
• Só o som (M4A ou WAV), GIF ou um quadro em PNG
• O vídeo inteiro ou só um trecho

PRIVACIDADE
Seus vídeos, fotos, gravações e legendas não são enviados a nós nem a um serviço de edição: o trabalho é feito no aparelho. O app usa a internet para baixar os modelos de legendas automáticas e da qualidade Detalhado de Remover fundo, quando você usa esses recursos.

BOM SABER
• Precisa do Android 10 ou mais recente
• O modelo de legendas é baixado uma vez e tem de 81 a 539 MB, conforme a qualidade escolhida
• A qualidade Detalhado de Remover fundo é opcional e baixa 25 MB, uma vez
• Remover fundo encontra pessoas, não objetos nem animais
• Mantenha o app aberto enquanto exporta
• Vídeos longos e em 4K dependem da potência e do espaço livre do celular
```

## English (United States), en-US

<!-- en-US title -->
```text
{NAME}: Video Editor
```

<!-- en-US short -->
```text
Cut, caption and finish videos on your phone. Editing happens on the device.
```

<!-- en-US full -->
```text
{NAME} is a multi-track video editor for your phone. Put videos, photos and sounds together, cut them, add text, adjust the color and save the result to your gallery. There is no account to create, and the app shows no ads.

TIMELINE
• Main track, overlays, audio, text and captions
• Split, trim, copy, duplicate, reverse and freeze a frame
• Clip speed, with the pitch of the voice kept
• Keyframes for position, zoom, rotation, opacity and volume
• Undo and redo, and projects that save themselves

AUTO CAPTIONS
• Your phone listens to the speech and writes captions with their timing
• English, Portuguese, Spanish and other languages
• Animated styles that follow each word, find and replace
• Imports and exports SRT files

PICTURE
• Filters, color adjustments, effects, transitions and animations
• Crop, masks, layer blending and green screen
• Remove background: keeps the people and puts a color, a blur or another video behind them
• Wide, tall and square formats, with a blurred background for clips of another shape

SOUND
• Music and sounds from your phone, and voice-over recording
• Less noise, even loudness, an equalizer and voice effects
• Music that gets quieter while other tracks have sound, and beat markers

TEXT AND SHAPES
• Templates, outline, shadow, glow and animations
• Arrows, speech bubbles, circles and other shapes

EXPORT
• MP4 from 720p to 4K, or HEVC on devices that support it
• Sound only (M4A or WAV), a GIF or one frame as PNG
• The whole video or just a part

PRIVACY
Your videos, photos, recordings and captions are not sent to us or to an editing service: the work is done on the device. The app uses the internet to download the models for auto captions and for the Fine quality of Remove background, when you use those features.

GOOD TO KNOW
• Needs Android 10 or later
• The captions model is downloaded once and takes 81 to 539 MB, depending on the quality you choose
• The Fine quality of Remove background is optional and downloads 25 MB, once
• Remove background finds people, not objects or animals
• Keep the app open while it exports
• Long and 4K videos depend on the power and free space of the phone
```

## Imagens

Medidas: [9866151](https://support.google.com/googleplay/android-developer/answer/9866151) e
[especificação do ícone](https://developer.android.com/distribute/google-play/resources/icon-design-specifications).

| Arquivo | O que o Google pede |
|---|---|
| `art/icon-512.png` | 512 × 512, PNG de 32 bits, até 1024 KB, quadrado cheio (o Google arredonda) |
| `art/feature-1024x500-pt-BR.png` e `-en-US.png` | 1024 × 500, JPEG ou PNG de 24 bits sem transparência |

> **O ícone atual não é nosso.** É o logotipo do projeto original: `brand/marks/icon.svg` é idêntico, byte a byte, ao
> de [OpenCut-app/OpenCut](https://github.com/OpenCut-app/OpenCut), e `ic_launcher_foreground.xml` foi copiado dele.
> A licença MIT cobre o código; ela não dá licença de marca. O Google proíbe ícones e títulos que sugiram
> ligação com outro app ([9888374](https://support.google.com/googleplay/android-developer/answer/9888374)).
> **Não envie `icon-512.png` à loja**: serve só de medida e prévia. Desenhe outro ícone em
> `res/drawable/ic_launcher_foreground.xml` (e o fundo) e rode `art.py` de novo. O gradiente das capas também vem do
> ícone atual e muda junto. As capas atuais dizem "OpenCut": refaça com o nome escolhido.

Texto alternativo da capa (até 140 caracteres): "Nome do app sobre uma linha do tempo com legendas, clipes e som." /
"App name over a timeline with captions, clips and sound."

### Capturas de tela

O Google aceita de 2 a 8 por tipo de aparelho, PNG de 24 bits ou JPEG, até 8 MB, lados de 320 a 3840 px, e o maior até
2,3 vezes o menor. Para poder ser recomendado em destaque: pelo menos 4, em 9:16, com 1080 × 1920 ou mais. Faça
**8 em 1080 × 1920**, uma série em português e outra em inglês. Um celular de tela 1080 × 2400 passa no limite (2,22),
mas não é 9:16: use um emulador em 1080 × 1920.

| # | Tela | O que deve aparecer |
|---|---|---|
| 1 | Editor | Um vídeo em pé, com várias faixas: clipes, uma sobreposição, música e legendas |
| 2 | Legendas automáticas | Legenda animada sobre alguém falando, com a palavra da vez destacada |
| 3 | Remover fundo | A pessoa sobre outro fundo, com o painel aberto |
| 4 | Textos | Um texto com estilo na imagem e os modelos no painel |
| 5 | Filtros ou ajustes | A grade de filtros e o resultado na imagem |
| 6 | Som | Painel de som: menos ruído, equalizador, efeito de voz |
| 7 | Transições ou quadros-chave | Dois clipes com uma transição entre eles |
| 8 | Exportar | Resolução e formato escolhidos, antes de começar |

Cuidados: só telas reais do app, sem mãos nem moldura de celular; só vídeos, músicas e rostos **seus ou com
autorização**; bateria e notificações discretas. Não mostre a tela de Formato: ela cita nomes de outras redes. Refaça
todas depois da troca de nome e ícone. Tablet, dobrável e Chromebook são séries à parte e podem ficar para depois: o app
ainda não tem tela própria para eles.

**Situação**: nenhuma captura foi feita ainda.
