# Conteúdo do app / App content

Respostas para **Monitorar e melhorar > Políticas e programas > Conteúdo do app**
([9859455](https://support.google.com/googleplay/android-developer/answer/9859455)). A segurança dos dados está em
[data-safety.md](data-safety.md). As perguntas exatas só aparecem dentro do Console: aqui vai a resposta por assunto; se
uma pergunta disser outra coisa, vale o que ela diz.

| Declaração | Resposta | Motivo |
|---|---|---|
| Política de Privacidade | `https://st3rbenk.github.io/OpenCut/privacidade-android.html` | Depois de publicá-la. O app leva a ela em Sobre, como o Google exige |
| Anúncios | Não contém | Nenhum SDK nem anúncio próprio |
| Detalhes de login | Todo o app funciona sem acesso especial | Não há conta |
| Classificação do conteúdo | Questionário abaixo | |
| Público-alvo | 13 a 15, 16 a 17 e 18 anos ou mais | Abaixo |
| Segurança dos dados | Não coleta nem compartilha | [data-safety.md](data-safety.md) |
| Notícias e revistas | Não é app de notícias | Nem se descreve assim ([16189314](https://support.google.com/googleplay/android-developer/answer/16189314)). "News" no app é só um estilo de texto |
| Governo | Não é de governo nem em nome dele | [9514050](https://support.google.com/googleplay/android-developer/answer/9514050) |
| Recursos financeiros | Não oferece nenhum | Obrigatório responder mesmo assim ([13849271](https://support.google.com/googleplay/android-developer/answer/13849271)) |
| Saúde | Não oferece nenhum | Obrigatório responder mesmo assim, já no teste fechado ([14738291](https://support.google.com/googleplay/android-developer/answer/14738291)) |
| ID de publicidade | Não usa | Sem `AD_ID` no manifesto ([6048248](https://support.google.com/googleplay/android-developer/answer/6048248)) |
| Serviços em primeiro plano | Não usa | Se a exportação passar a rodar em segundo plano, será preciso declarar o tipo, com um vídeo de demonstração ([13392821](https://support.google.com/googleplay/android-developer/answer/13392821)) |
| Permissões sensíveis (SMS, chamadas etc.) | Não usa | Só internet e microfone |

## Classificação do conteúdo

Feita por um questionário; as notas vêm das entidades de classificação, não do Google nem de nós
([9859655](https://support.google.com/googleplay/android-developer/answer/9859655)). O e-mail pedido recebe as mensagens da IARC.

- **Categoria**: a de utilitários, produtividade ou "outros apps". Não é jogo nem rede social.
- Violência, medo, sexo, nudez, linguagem imprópria, drogas, álcool, tabaco, apostas, humor grosseiro: **Não**. O app não traz vídeos nem músicas; só filtros, formas e estilos de texto.
- Os usuários interagem ou trocam conteúdo pelo app: **Não**. Não há feed, conversa nem publicação. Compartilhar abre outro app, escolhido pela pessoa.
- Mostra a localização do usuário a outros: **Não**. Compartilha dados pessoais com terceiros: **Não**.
- Compras digitais: **Não**. Navegador ou busca na internet: **Não**.

A nota só se conhece no fim do questionário.

## Público-alvo

Marque só as faixas de **13 anos em diante**. O Google pede para marcar apenas idades para as quais o app foi feito;
incluir menores de 13 leva às regras do programa Famílias
([9867159](https://support.google.com/googleplay/android-developer/answer/9867159)). O Google lembra que as leis de cada
país podem tratar outros menores como crianças; na dúvida, marcar só 18 anos ou mais é a escolha mais restrita.
Se perguntarem se a página pode atrair crianças: não; não há personagens, jogos nem linguagem infantil.

## Conteúdo gerado por IA

A política trata de conteúdo criado por modelos generativos a partir de comandos
([13985936](https://support.google.com/googleplay/android-developer/answer/13985936)); melhorias de um recurso existente em
apps de produtividade ficam de fora ([14094294](https://support.google.com/googleplay/android-developer/answer/14094294)).
As redes daqui transcrevem a fala e recortam pessoas: não criam imagem, voz nem texto novo. Na nossa leitura, a exigência
de um botão de denúncia não se aplica. Uma função generativa no futuro muda isso.

## Direitos autorais

O app edita arquivos que a pessoa já tem; não baixa vídeos nem músicas da internet. A página da loja também não deve
sugerir isso ([9888072](https://support.google.com/googleplay/android-developer/answer/9888072)).
