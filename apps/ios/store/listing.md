# Textos da App Store

Os mesmos servem para iPhone, iPad e Mac, salvo onde indicado. Limites da Apple:
[nome e subtítulo](https://developer.apple.com/help/app-store-connect/reference/app-information/app-information/) 30 caracteres,
[palavras-chave](https://developer.apple.com/help/app-store-connect/reference/app-information/platform-version-information/) 100 bytes,
texto promocional 170, descrição 4000. Confira com `apps/ios/tools/check-listing.py`.

- **Categoria**: Foto e Vídeo. Secundária: Produtividade.
- **Suporte** (obrigatório): `https://github.com/gume-app/gume/issues`
- **Site**: `https://gume-app.github.io/gume/`
- **Privacidade** (obrigatório): `https://gume-app.github.io/gume/privacidade-ios.html`
- **Copyright**: o ano e o nome do dono da conta, por exemplo `2026 Gume`
- **Preço**: grátis, sem compras no app.

## Português (Brasil)

<!-- pt name -->
```text
Gume: Editor de vídeo
```

<!-- pt subtitle -->
```text
Corte, legende e exporte
```

<!-- pt keywords -->
```text
cortar,legenda,legendas automáticas,juntar,texto,música,narração,filtros,fundo,montagem,som
```

<!-- pt promo -->
```text
Edite vídeos com várias faixas, gere legendas no próprio aparelho e exporte sem marca d'água. Sem conta e sem anúncios.
```

<!-- pt description -->
```text
Gume é um editor de vídeo com várias faixas. Junte vídeos, fotos e sons, corte, escreva, ajuste as cores e exporte. Não é preciso criar conta, não há anúncios e o vídeo sai sem marca d'água.

LINHA DO TEMPO
• Faixa principal, sobreposições, áudio, textos e legendas
• Dividir, aparar, duplicar, inverter e congelar um quadro
• Velocidade do clipe, mantendo o tom da voz
• Quadros-chave para posição, zoom, rotação, opacidade e volume
• Desfazer e refazer, com projetos salvos automaticamente

LEGENDAS AUTOMÁTICAS
• O aparelho ouve a fala e escreve as legendas já no tempo certo
• Português, inglês, espanhol e outros idiomas
• Estilos animados que acompanham cada palavra
• Importa e exporta arquivos SRT

IMAGEM
• Filtros, ajustes de cor, efeitos, transições e animações
• Máscaras, mistura de camadas e fundo verde
• Remover fundo: mantém as pessoas e troca o que está atrás
• Formatos deitado, em pé e quadrado

SOM
• Música, sons e gravação de narração
• Menos ruído, volume parelho, equalizador e efeitos de voz
• Música que abaixa durante a fala e marcação das batidas

TEXTOS E FORMAS
• Estilos prontos, contorno, sombra e animações
• Setas, balões, círculos e outras formas

EXPORTAR
• MP4 de 720p a 4K, ou HEVC, que ocupa menos espaço
• Só o som, GIF ou um quadro em PNG

PRIVACIDADE
Seus vídeos, fotos, gravações e legendas não são enviados a ninguém: o trabalho é feito no aparelho. A internet é usada só para baixar os modelos de legendas e do modo Detalhado de Remover fundo, quando você pede.

BOM SABER
• O modelo de legendas é baixado uma vez e tem de 81 a 539 MB, conforme a qualidade
• Remover fundo encontra pessoas, não objetos nem animais
• Mantenha o app aberto enquanto exporta

O Gume tem código aberto.
```

## English (U.S.)

<!-- en name -->
```text
Gume: Video Editor
```

<!-- en subtitle -->
```text
Cut, caption and export
```

<!-- en keywords -->
```text
trim,captions,subtitles,auto captions,merge,text,music,voice over,filters,background,montage,sound
```

<!-- en promo -->
```text
Edit videos on many tracks, write captions right on your device and export with no watermark. No account and no ads.
```

<!-- en description -->
```text
Gume is a multi-track video editor. Put videos, photos and sounds together, cut them, add text, adjust the color and export. There is no account to create, there are no ads, and the video has no watermark.

TIMELINE
• Main track, overlays, audio, text and captions
• Split, trim, duplicate, reverse and freeze a frame
• Clip speed, with the pitch of the voice kept
• Keyframes for position, zoom, rotation, opacity and volume
• Undo and redo, with projects that save themselves

AUTO CAPTIONS
• Your device listens to the speech and writes captions with their timing
• English, Portuguese, Spanish and other languages
• Animated styles that follow each word
• Imports and exports SRT files

PICTURE
• Filters, color adjustments, effects, transitions and animations
• Masks, layer blending and green screen
• Remove background: keeps the people and changes what is behind them
• Wide, tall and square formats

SOUND
• Music, sounds and voice-over recording
• Less noise, even loudness, an equalizer and voice effects
• Music that gets quieter during speech, and beat markers

TEXT AND SHAPES
• Ready-made looks, outline, shadow and animations
• Arrows, speech bubbles, circles and other shapes

EXPORT
• MP4 from 720p to 4K, or HEVC, which takes less space
• Sound only, a GIF or one frame as PNG

PRIVACY
Your videos, photos, recordings and captions are not sent to anyone: the work is done on the device. The internet is used only to download the models for captions and for the Fine mode of Remove background, when you ask for them.

GOOD TO KNOW
• The captions model is downloaded once and takes 81 to 539 MB, depending on the quality
• Remove background finds people, not objects or animals
• Keep the app open while it exports

Gume is open source.
```

## Capturas de tela

De 1 a 10 por tamanho, em PNG ou JPEG, sem transparência
([medidas](https://developer.apple.com/help/app-store-connect/reference/app-information/screenshot-specifications/)). A Apple reduz as maiores para os outros aparelhos.

| Aparelho | Medida | De onde tirar |
|---|---|---|
| iPhone | 1320 × 2868 | Simulador do iPhone Pro Max |
| iPad | 2064 × 2752 | Simulador do iPad Pro de 13 polegadas |
| Mac | 2880 × 1800 ou 1440 × 900 | A janela do app, em tela cheia |

O teste no GitHub já guarda telas nos dois primeiros tamanhos, mas com um vídeo de teste (barras coloridas). **Para a loja é
preciso um vídeo seu**, com imagem, música e pessoas autorizadas. Sugestão de telas:

1. Editor com clipes, texto e música
2. Legendas acompanhando a fala
3. Remover fundo
4. Estilos de texto
5. Filtros
6. Exportar

Não mostre nomes ou logotipos de outros aplicativos.
