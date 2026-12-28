# Os programas que assinam e imprimem

**Não procures aqui os programas que assinam e desenham faturas verdadeiras.** A AT respondeu que o módulo da assinatura não se disponibiliza e que as fontes dos modelos das faturas não se distribuem ([pedido 2](duvidas-at.md#pedido-2-código-aberto)). As versões de `assinatura/` e `impressao/` que ainda cá estão vão sair, e as próximas já não aparecem aqui. Fica o que o servidor lhes diz, e [dois programas só para testes](#os-programas-só-para-testes), que chegam para desenvolver tudo o resto.

O servidor não assina nem desenha documentos. Pede-o a dois programas à parte: o que assina é o único que lê a chave privada, e uma falha no que faz os PDF nunca pára quem emite. O servidor não sabe quem os escreveu, nem depende do código deles.

**O que dizem uns aos outros está em [`servidor/protocol`](../servidor/protocol/src/lib.rs)**, uma só vez: os tipos, os limites e as verificações. O servidor e os programas usam o mesmo pacote.

## Assinar

O servidor abre o socket em `OPEN_FATURA_SIGNING`, escreve uma linha de JSON e recebe outra ([`signing.rs`](../servidor/protocol/src/signing.rs)):

```json
{"date":"2026-03-10","systemEntryDate":"2026-03-10T15:00:00","number":"FT A/1","gross":"12.30","previousSignature":null}
```

```json
{"result":"signed","signature":"<172 caracteres em base64>","keyVersion":1}
```

```json
{"result":"refused","reason":"the total isn't a decimal number"}
```

- **O programa recebe os campos e nunca um texto.** É ele que escreve o que se assina, com o motor (Portaria n.º 363/2010, artigo 6.º). Qualquer outro campo é recusado.
- **`previousSignature` vem sempre**, com `null` no primeiro documento da série. Se faltasse sem ninguém dar por isso, o documento ficava fora da cadeia.
- **Uma ligação por documento**, e no máximo 16 ao mesmo tempo. O programa tem de aceitar mais algumas, porque pode demorar a dar por uma que acabou: o de assinatura aceita 32. Uma linha tem até 4096 bytes. Se passar disso, a ligação fecha-se sem resposta.
- **Tem 5 segundos para responder**, porque a série fica à espera.
- **O servidor não acredita na resposta.** Confere a assinatura com a chave pública dessa versão antes de gravar, por isso um programa errado não gasta números.
- **Quem abre o socket consegue assinar.** O programa cria-o só para o dono e o grupo, e a pasta onde está tem de estar fechada aos outros.

## Imprimir

O servidor corre o programa em `OPEN_FATURA_PRINTING` uma vez por documento, sem variáveis de ambiente e na pasta `/`. Escreve uma folha em JSON na entrada e lê o PDF na saída ([`printing.rs`](../servidor/protocol/src/printing.rs)). O tipo `Sheet` diz o que é cada campo.

| Como acaba | O que o servidor conclui |
|---|---|
| `0`, com um PDF inteiro | Está feito |
| `1`, com o motivo na saída de erros | Este documento não se consegue imprimir, e repetir dá o mesmo |
| Outro número, um sinal ou meio PDF | O programa falhou. Pode tentar-se outra vez |
| Passaram 20 segundos | Demorou demais, e o servidor termina-o |

- **O servidor decide todas as palavras, e o programa só as põe na página.** Não acrescenta nada sobre a lei nem sobre a empresa.
- **Em todas as páginas:** o tipo e o número, quem emite, os avisos, a marca de água, o ATCUD e "Página x de y", com o valor transportado e a transportar. Os totais só vão na última (Despacho n.º 8632/2014, 2.2.11; Portaria n.º 195/2020, artigo 4.º, n.º 3).
- **O texto nunca é código**, venha de onde vier.
- **As letras** que um documento pode ter estão em [`letters.rs`](../servidor/protocol/src/letters.rs), com o que se faz às outras. O servidor confere-as antes de emitir, porque um documento emitido já não muda. O programa tem de aceitar todas as da lista.
- **O mesmo documento dá sempre os mesmos bytes.**

## Os programas só para testes

Estão em `testes/`. Servem os testes do servidor e quem desenvolve, e falam com ele da mesma maneira. **Nada do que sai deles tem valor.**

```sh
cargo build --locked -p open-fatura-testes
target/debug/open-fatura-assinatura-de-teste <pasta das chaves públicas> <socket>
target/debug/open-fatura-impressao-de-teste < folha.json > folha.pdf
```

- **A chave nasce quando o programa arranca e acaba com ele.** Nunca é escrita, e não há maneira de lhe dar outra. Só a metade pública fica na pasta, com o número a seguir ao último: `1.txt`, depois `2.txt`.
- **O servidor só aceita estas chaves com o produtor fictício.** Têm 257 no expoente público, em vez do 65537 habitual, e isso vê-se na chave pública. Uma versão com um produtor verdadeiro não arranca com uma delas, nem emite. É essa a proteção. E o programa recusa uma pasta que tenha chaves de outro tipo, para nunca juntar a sua às de uma instalação verdadeira.
- **O PDF só tem texto.** Cada página começa por "Impressor de testes: este documento não tem valor", e o total leva "(sem valor)" ao lado. A frase serve também para notas e recibos. Leva todas as palavras que o servidor mandou e, em vez do código QR, o texto que ele teria. Uma letra que a Courier não tenha vai com o número dela, como `[U+0416]`.

Porque não os tomamos pelo "módulo da assinatura" está na [dúvida 2.8](duvidas-at.md).

Para correr os testes de impressão do servidor com outro programa, põe o caminho completo dele em `OPEN_FATURA_TEST_PRINTING`:

```sh
OPEN_FATURA_TEST_PRINTING=<programa> cargo test --locked -p open-fatura-servidor --test printing
```

## Escrever outro programa, ou mudar o protocolo

As verificações estão em [`checks`](../servidor/protocol/src/checks.rs). Falam com o programa por fora, como o servidor, e **todos os programas correm as mesmas** nos seus testes, com `signing_program` ou `printing_program`. Também leem o código QR, como um telemóvel. Assim, nenhum pode afastar-se dos outros sem um teste falhar. Precisam da funcionalidade `checks`, que o servidor não leva.

O que é só de um programa, como a maneira de guardar a chave ou o desenho da página, testa-se ao lado dele, e não aqui.

Se mudares o protocolo:

1. Muda os tipos ou os limites, e junta a verificação que falha a quem não os cumprir.
2. Corre os testes de todos os programas. Um campo novo é recusado por quem não o conhece, de propósito: é melhor uma fatura por imprimir do que uma sem a informação que falta.
3. Quem tiver um programa noutro repositório só dá pela mudança quando atualizar a versão deste pacote. Diz no pull request o que tem de mudar.
