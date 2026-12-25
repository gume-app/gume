# Textos da loja

Imagens nesta pasta: `logo-300.png` e as cinco capturas.

- **Categoria**: Foto e vídeo (Photo & video)
- **Preço**: grátis
- **Política de privacidade**: https://github.com/gume-app/gume/blob/main/PRIVACY.md
- **Site**: https://github.com/gume-app/gume
- **Suporte**: https://github.com/gume-app/gume/issues

## Português (Brasil)

**Descrição curta**: Editor de vídeo com várias faixas, legendas automáticas, efeitos e exportação até 4K. Grátis, sem conta.

**Descrição**

Edite seus vídeos no seu computador, sem conta e sem enviar nada para a internet.

Monte o vídeo em várias faixas, com vídeos, fotos, músicas e narração. Corte, arraste, mude a velocidade, toque ao contrário e adicione transições. Use filtros, efeitos, máscaras e quadros-chave.

Tire o fundo de um vídeo com pessoas, sem precisar de tela verde. Corte as pausas de uma fala de uma vez. Se quiser, ligue o seu próprio assistente de IA e peça as edições por texto: vem desligado, e você pode parar ou desfazer tudo.

As legendas automáticas funcionam em 30 idiomas, no seu próprio computador, depois de baixar um modelo de voz (82, 264 ou 539 MB). Escolha um estilo pronto, destaque a palavra falada e mude várias legendas de uma vez.

Exporte em 16:9, 9:16, 1:1, 4:5 ou 4:3, em MP4 até 4K, GIF ou só o áudio.

A interface está em inglês. O Gume é um projeto de código aberto (licença MIT), feito pela comunidade: https://github.com/gume-app/gume

**Recursos**
- Várias faixas de vídeo, foto, texto e áudio
- Legendas automáticas em 30 idiomas, sem enviar o áudio
- 13 efeitos, 21 filtros, máscaras e quadros-chave
- 16 estilos de texto e destaque da palavra falada
- Remoção de fundo com ou sem tela verde, e corte automático das pausas
- Exportação em MP4 até 4K, GIF ou só o áudio

**Novidades desta versão**

O aplicativo agora se chama Gume, com ícone novo. Seus projetos continuam abrindo.

- Corte de pausas em todas as faixas de uma vez
- Remoção de fundo sem tela verde
- Edição pelo seu próprio assistente de IA (opcional)
- Aceleração só da imagem, mantendo o som
- Reprodução mais fluida e exportação mais rápida e segura

**Palavras-chave**: editor de vídeo, legendas automáticas, cortar vídeo, reels, tiktok, shorts, timeline

## English

**Short description**: Multi-track video editor with automatic captions, effects and export up to 4K. Free, no account.

**Description**

Edit your videos on your own computer, with no account and nothing uploaded.

Build your video on several tracks, with videos, photos, music and narration. Cut, drag, change the speed, play clips backwards and add transitions. Use filters, effects, masks and keyframes.

Remove the background behind people, without a green screen. Cut all the pauses of a talk at once. If you like, connect your own AI assistant and ask for edits in words: it is off until you turn it on, and you can stop it or undo it whole.

Automatic captions work in 30 languages, on your own computer, after you download a speech model (82, 264 or 539 MB). Pick a ready-made look, highlight the spoken word and restyle many captions at once.

Export in 16:9, 9:16, 1:1, 4:5 or 4:3, as MP4 up to 4K, GIF or sound only.

Gume is an open-source project (MIT license), made by the community: https://github.com/gume-app/gume

**Features**
- Several tracks for video, photos, text and sound
- Automatic captions in 30 languages, without uploading the audio
- 13 effects, 21 filters, masks and keyframes
- 16 text looks and spoken-word highlighting
- Background removal, with or without a green screen, and automatic pause cutting
- Export as MP4 up to 4K, GIF or sound only

**What's new in this version**

The app is now called Gume, with a new icon. Your projects still open.

- Cut pauses on every track at once
- Background removal without a green screen
- Editing by your own AI assistant (optional)
- Speed up only the picture, keeping the sound
- Smoother playback, and faster, safer exports

**Keywords**: video editor, automatic captions, cut video, reels, tiktok, shorts, timeline

## Perguntas da análise

**Por que o aplicativo precisa de `runFullTrust`?**
> This is a classic Win32 desktop video editor packaged as MSIX. It needs full trust to run as a regular desktop app: it opens and saves media files the user picks, decodes and encodes video with bundled FFmpeg libraries, and draws with Direct3D. It installs no drivers or services and does not need administrator rights.

**Notas para quem testa (notes for certification)**
> No account needed. Choose New project, click Import and pick a video, then press the + on its thumbnail and Export. The microphone is only used by the voice-over button. Automatic captions first ask to download a speech model.
