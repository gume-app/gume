# Segurança dos dados / Data safety

Respostas para **Conteúdo do app > Segurança dos dados**. Regra: [answer/10787469](https://support.google.com/googleplay/android-developer/answer/10787469).
Conferido no código em 24/12/2026. Se entrar um SDK, um relatório de erros ou outro acesso à internet, refaça.

## Respostas no Console

| Pergunta (EN) | Resposta | Por quê |
|---|---|---|
| Does your app collect or share any of the required user data types? | **No / Não** | Nada do usuário sai do aparelho por ação do app (abaixo) |
| Is all of the user data collected by your app encrypted in transit? | Só aparece se a resposta acima for sim | Os downloads usam HTTPS |
| Do you provide a way for users to request that their data is deleted? | Idem | Não há conta nem dados conosco. O usuário apaga tudo no aparelho |
| Independent security review | Não | Opcional e pago; não foi feito |
| Política de privacidade | Obrigatória mesmo sem coleta | O Google exige o link no Console **e dentro do app** ([10144311](https://support.google.com/googleplay/android-developer/answer/10144311)) |

Para o Google, "coletar" é transmitir dados para fora do aparelho; o que só é processado nele não se declara.

## Cada tipo de dado

| Tipo | O app acessa? | Sai do aparelho? | Prova no código |
|---|---|---|---|
| Fotos e vídeos | Os que a pessoa escolhe | Não | `panels/MediaPanel.kt` usa os seletores do sistema; `MediaFiles.kt` (`copyIn`) copia para `filesDir/media` |
| Músicas, áudio, arquivos | Os que a pessoa escolhe, também SRT | Não | os mesmos arquivos (`OpenMultipleDocuments`, `OpenDocument`) |
| Gravação de voz | Só ao tocar em Gravar | Não | `panels/SoundPanels.kt` (`VoiceOverPanel`); o arquivo fica em `filesDir/recordings` |
| Fala, para as legendas | O som do projeto | Não | `crates/editor/src/autocaption.rs`: o whisper.cpp roda no aparelho |
| Rosto e corpo, em Remover fundo | A imagem do vídeo | Não | `crates/editor/src/cutout.rs`: a rede roda no aparelho; separa pessoa de fundo, não identifica ninguém |
| Textos, legendas, projetos | Sim | Não pelo app (veja Backup) | `Projects.kt`, `filesDir/projects` |
| Localização, contatos, mensagens, agenda, saúde, finanças, navegação, apps instalados | Não | Não | Nenhuma permissão nem API |
| Identificadores, ID de publicidade | Não | Não | Sem Play Services nem SDK de anúncios em `app/build.gradle.kts` |
| Falhas e diagnóstico | Não | Não | Sem SDK de relatório. O FFmpeg escreve no log do aparelho (`rust/src/logcat.rs`) |

O Google pode mostrar falhas no Android vitals a partir dos dados do próprio sistema; não é o app que envia.

## Quando o app usa a internet

Só há dois endereços no app Android, e nenhum acesso ao abrir:

| Quando | Endereço | O que baixa | Código |
|---|---|---|---|
| A pessoa baixa um modelo de fala, ou manda gerar legendas sem tê-lo | `https://huggingface.co/ggerganov/whisper.cpp/…` | 81, 264 ou 539 MB, uma vez | `autocaption.rs`, `Quality::model` |
| A pessoa confirma o download da qualidade Detalhado | `https://huggingface.co/Xenova/modnet/…` | 25 MB, uma vez | `cutout.rs`, `Quality::download` |

- O Hugging Face redireciona para a rede de distribuição dele (`us.aws.cdn.hf.co` no teste de 24/12/2026; o endereço pode variar).
- É um `GET` sem corpo, sem conta e sem identificador (`download.rs`, `fetch`). O arquivo é conferido por SHA-256.
- Como em qualquer acesso, o Hugging Face recebe o **IP**. O Google manda declarar o IP conforme o uso, por exemplo
  se ele servir para deduzir a localização. Nós não recebemos nem usamos o IP; por isso, "Não". A política de privacidade conta isso.
- O download do codec da Cisco (`openh264.rs`) e a busca por versão nova são do app de computador: o primeiro só é
  compilado com `target_os = "linux"`, que não inclui o Android; a segunda fica em `apps/desktop`.
- Não há WebView. A tela Sobre tem links (política, código-fonte e licenças), que só abrem no navegador quando a pessoa toca neles.

## Compartilhar

O botão Compartilhar depois de exportar entrega o vídeo ao app que a pessoa escolher (`panels/ExportPanel.kt`,
`ACTION_SEND`). O Google dispensa declarar transferência iniciada pelo usuário, quando ele espera por ela.

## Backup do Android: o ponto para o dono decidir

O manifesto tem `allowBackup="true"`. Com as regras atuais (`res/xml/data_extraction_rules.xml` e `backup_rules.xml`):

- **Na nuvem**: só a pasta `projects` (o arquivo do projeto, com textos, legendas e nomes de arquivos; sem vídeos).
- **De celular para celular**: projetos, mídia e gravações.

Segundo o [Android](https://developer.android.com/identity/data/autobackup), o backup vai para uma pasta privada no Google
Drive **do próprio usuário**, até 25 MB, com criptografia de ponta a ponta a partir do Android 9 quando há PIN, senha ou
padrão de bloqueio. O desenvolvedor não tem acesso.

A página de Segurança dos dados tem uma pergunta parecida ([10787469](https://support.google.com/googleplay/android-developer/answer/10787469)):
não é preciso declarar coleta quando a própria pessoa escolhe enviar os dados à conta dela no Google Drive ou Dropbox,
valem os termos desse serviço e o app nunca acessa o que foi enviado; o Google avisa que depende de como foi feito. Isso apoia
o "Não", mas **a página não cita o backup automático do Android**, em que a pessoa não escolhe cada envio. Nossa leitura
é que ele também não é coleta do app; a política o explica. Quem quiser eliminar a dúvida pode
desligar só a cópia na nuvem; em troca, os projetos se perdem com o celular. Em `data_extraction_rules.xml`, troque o `<include>` de
`<cloud-backup>` por `<exclude domain="root" path="." />` e, em `backup_rules.xml`, ponha `requireFlags="deviceToDeviceTransfer"` em
`projects/`. **Não apague a seção `<cloud-backup>`**: sem ela, o Android manda tudo para a nuvem
([regra](https://developer.android.com/identity/data/autobackup)).

## Permissões

| Permissão | Para quê | Quando é pedida |
|---|---|---|
| `INTERNET` | Baixar os modelos acima | Não aparece pedido: é dada na instalação |
| `RECORD_AUDIO` | Narração | No primeiro toque em Gravar. Negar não atrapalha o resto; o microfone é `required="false"` |
| `…DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION` | Interna, posta pela biblioteca AndroidX | Nunca; não dá acesso a nada |

Lista tirada do manifesto final de uma compilação do checkout principal, não do AAB que vai à loja: confira de novo nele.
O app não pede acesso à galeria: usa os seletores do sistema e salva pelo `MediaStore`, que não exige permissão desde o
Android 10. Assim, a declaração de permissões de fotos e vídeos ([16558241](https://support.google.com/googleplay/android-developer/answer/16558241)) não se aplica.

## English summary for the form

The app collects and shares no user data. Picked media, recordings, captions and projects are processed and stored on the
device. The network is used only to download speech and background models from Hugging Face, when the user asks for them;
those requests carry no user content or identifier, though the host sees the IP address. Android's own backup may copy
project files (text only, no media) to the user's private Google Drive.
