# Licenças do app Android

Levantamento técnico de 24/12/2026, não é parecer jurídico.

## Situação hoje

**A tela Sobre** (`AboutScreen.kt`, no ⓘ da tela inicial) mostra a política de privacidade, o aviso e o código-fonte do
FFmpeg e as licenças, com os textos em `app/src/main/assets/licenses/`. Falta publicar o código-fonte do FFmpeg por nossa conta (abaixo).

## O que a tela mostra

| Peça | Onde está | Licença | Na tela |
|---|---|---|---|
| OpenCut, o código de origem | tudo | MIT, "Copyright 2026 OpenCut" (`/LICENSE`) | O texto. **Continua obrigatório com outro nome** |
| FFmpeg 8.1.3 | `libav*.so`, `libsw*.so` | LGPL 2.1 ou posterior | O aviso, o texto da licença e o link do código |
| whisper.cpp e ggml | `libopencut.so` | MIT | O texto e os autores, em `Rust-libraries.txt` |
| Bibliotecas Rust, umas 100 | `libopencut.so` | Quase todas MIT ou Apache 2.0; também ISC, BSD-3, Zlib, Unicode-3.0, CDLA-Permissive-2.0, Unlicense e WTFPL | A lista, com os textos, em `Rust-libraries.txt` |
| AndroidX, Compose, Kotlin e corrotinas | o código Kotlin compilado | Apache 2.0 | O texto |
| libc++ do NDK | `libc++_shared.so` | Apache 2.0 com exceção LLVM | O texto, tirado do `NOTICE` do NDK |
| Selfie segmentation, do MediaPipe | dentro de `libopencut.so` | Apache 2.0 ([versão usada](https://huggingface.co/onnx-community/mediapipe_selfie_segmentation)) | O texto |
| Inter | `res/font` | SIL OFL 1.1 | O texto |
| Lucide | `res/drawable/ic_*` | ISC (partes do Feather, MIT) | O texto |
| MODNet | Baixado pela pessoa | Apache 2.0 ([código](https://github.com/ZHKKKe/MODNet), [arquivo](https://huggingface.co/Xenova/modnet)) | O texto |
| Modelos Whisper | Baixados pela pessoa | MIT ([OpenAI](https://github.com/openai/whisper), [arquivo](https://huggingface.co/ggerganov/whisper.cpp)) | Crédito e link da licença |

As outras fontes dos textos vêm do próprio celular (`/system/fonts`), não do app. `Rust-libraries.txt` sai de
`apps/android/tools/rust-licences.py`: **rode de novo quando o `Cargo.lock` mudar**. Onze bibliotecas (as `rten`,
`ffmpeg-sys-next` e `jni-sys-macros`) não trazem arquivo de licença; delas a tela dá o nome da licença, os autores e o endereço.

## FFmpeg (LGPL)

O que já está certo, conforme a [lista do próprio FFmpeg](https://ffmpeg.org/legal.html):

- Compilado sem `--enable-gpl` nem `--enable-nonfree` (`crates/media/setup/setup.ts`).
- Ligação dinâmica, em arquivos `.so` separados.
- No app: o aviso, o texto da LGPL 2.1 e o link do código, na tela Sobre.
- Código sem alterações, com versão e SHA-256 fixos (`ffmpeg.json`) e a receita no repositório público.

O que falta:

1. **O código-fonte hospedado por nós.** Hoje o app só aponta para ffmpeg.org. A lista recomenda servir, junto do app, o código que
   corresponde exatamente aos binários e a linha de configuração. O caminho simples: publicar
   `ffmpeg-8.1.3.tar.xz` e os dois `BUILD.md` do Android numa versão do GitHub. A versão `ffmpeg-8.1.3-2` só tem os binários de computador.
2. O mesmo aviso na página de onde se baixa o app.
3. Não proibir, em termos de uso, a troca da biblioteca nem a engenharia reversa para isso (LGPL 2.1, seção 6).
   Repositório público e receita de compilação ajudam; a versão enviada à loja precisa ter sempre o código correspondente publicado.
4. No Console, avalie deixar desligada a "proteção automática", que mexe no app para barrar cópias modificadas: a LGPL dá à pessoa o direito de trocar a biblioteca.

## Patentes de H.264, HEVC e AAC: só os fatos

Licença de código e patente são coisas separadas; a LGPL do FFmpeg não resolve patentes.

- **Gravar H.264 e HEVC**: o app usa o codificador do celular (MediaCodec). Sem ele, o H.264 cai para MPEG-4 Parte 2, do FFmpeg.
- **Ler H.264, HEVC e AAC e gravar AAC**: é o FFmpeg dentro do app (`crates/media`).
- **H.264**: a tabela da [Via LA](https://www.via-la.com/licensing-programs/avc-h-264/) não cobra pelas primeiras 100 mil unidades por ano; depois, US$ 0,20 cada. Isso é o preço dentro de um contrato, não dispensa de licença.
- **AAC**: a [Via LA](https://www.via-la.com/licensing-programs/aac/) diz que fabricantes ou desenvolvedores de codificadores e decodificadores para o usuário final precisam de licença; a tabela começa em US$ 0,98 por unidade.
- **HEVC** tem mais de um grupo de licenças; não foi levantado.

Se e como isso vale para um app gratuito e de código aberto no Brasil é pergunta para um advogado.
