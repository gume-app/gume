# Respostas para o App Store Connect

As perguntas exatas aparecem só lá dentro. Se alguma disser outra coisa, vale o que ela diz: a responsabilidade é da sua conta.

## Privacidade do app

**Resposta: não coletamos dados** ("Data Not Collected").

A Apple considera *coletar* mandar dados para fora do aparelho de um jeito que você ou parceiros possam acessá-los depois
([definição](https://developer.apple.com/app-store/app-privacy-details/)). O que é processado só no aparelho não conta.

| O que o app usa | Sai do aparelho? |
|---|---|
| Vídeos, fotos, sons, legendas, projetos | Não |
| Voz gravada na narração | Não |
| Fala, para as legendas automáticas | Não: o reconhecimento é no aparelho |
| Download dos modelos, quando a pessoa pede | Baixa do Hugging Face, que recebe o endereço IP, como qualquer site. O app não manda nada junto e nós não recebemos nada |

Não há conta, anúncios, estatísticas nem rastreamento, então a pergunta de rastreamento (ATT) é **não**. O arquivo
`PrivacyInfo.xcprivacy`, dentro do app, declara o mesmo.

## Permissões que o app pede

| Permissão | Quando | Texto |
|---|---|---|
| Microfone | Ao gravar narração | "O Gume grava sua voz sobre o vídeo quando você usa a Narração." |
| Adicionar ao Fotos | Ao terminar uma exportação | "O Gume salva no Fotos os vídeos que você exporta." |

O app nunca lê a fototeca: a pessoa escolhe os arquivos no seletor do sistema.

## Classificação indicativa

Responda **não** ou **nenhum** a tudo: violência, sexo, linguagem, drogas, apostas, saúde, conteúdo de outras pessoas,
conversa, anúncios e navegação livre na internet. O esperado é **4+**
([categorias](https://developer.apple.com/help/app-store-connect/reference/app-information/age-ratings-values-and-definitions/)).
Não marque "Feito para crianças".

## Criptografia

- Usa criptografia? **Sim**, só HTTPS, para baixar os modelos.
- É da Apple? **Não**, é a biblioteca aberta rustls, com algoritmos padrão.
- Vai distribuir na França? Se **não**, nenhum documento é pedido
  ([Apple](https://developer.apple.com/help/app-store-connect/reference/app-information/export-compliance-documentation-for-encryption/)).

Por isso `ITSAppUsesNonExemptEncryption` **não** foi posto no app: a Apple pergunta a cada envio, e a resposta depende da sua decisão.

## Direitos de conteúdo

O app não traz vídeos nem músicas de terceiros. As fontes, os modelos e os efeitos têm licença que permite o uso ([licencas.md](licencas.md)).

## União Europeia: comerciante ou não

A Apple [exige a declaração](https://developer.apple.com/help/app-store-connect/manage-compliance-information/manage-european-union-digital-services-act-trader-requirements/)
de todos. Quem faz por hobby, sem intenção de lucro, provavelmente **não** é comerciante, mas a avaliação é sua.
Quem se declara comerciante tem endereço, telefone e e-mail mostrados na loja.

## Notas para quem revisa (cole em "App Review Information")

```text
No account is needed. To try the app: tap "New project", then "Add videos and photos" and pick any video. Tap the clip and "Split" to cut it, then "Export" to save it to Photos.

Auto captions: tap "Captions", choose a quality and download its model once (81 to 539 MB). Speech is recognized on the device.

The microphone is used only in "Voice". The app has no server and collects no data. It is open source: https://github.com/gume-app/gume
```
