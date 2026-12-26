---
name: trace-data-lifecycle
description: Usar antes de escrever ou mudar código que grava, emite, importa ou exporta dados, ou que fala com outro sistema (base de dados, ficheiros, rede, email, outro programa), e ao rever esse código. Inclui mudar o nome de um campo que se grava ou se envia. Não serve para funções pequenas de cálculo, textos, estilo visual ou nomes internos.
---

# Seguir o dado até ao fim

Uma peça raramente falha no que o pedido descreve. Falha nas pontas: em quem lhe entrega os dados, no que já existia, à segunda vez, em quem usa o resultado mais tarde. Os testes não avisam, porque saem da mesma cabeça que o código. Os exemplos oficiais também não, porque só mostram casos certos.

Antes do código, segue um dado concreto pela vida toda e vai buscar os casos **fora da tua cabeça**.

## 1. Preenche a tabela

| Momento | Pergunta | Onde procurar |
|---|---|---|
| **Chega** | Quem o produz de verdade e em que formas o entrega? E se quem chama se enganar ou não responder? | Ficheiro real ou documentação de quem o produz, código que chama |
| **Encontra** | O que já existe quando ele chega, feito antes, por outra pessoa, outro ecrã ou outra versão? | Tabelas, dados gravados, documentos emitidos |
| **Repete** | E à segunda vez: igual, com algo mudado entretanto, ao mesmo tempo, ou depois de falhar a meio? | O que fica gravado depois de cada passo que pode falhar |
| **Segue** | Quem o lê depois, e o que é que esse recusa? | Todos os usos. Passa o valor mais estranho que aceitas pela validação verdadeira de quem o lê: esquema oficial, validador local ou ambiente de testes, nunca um serviço em produção |
| **Acaba** | Como termina: fecha, anula, expira, muda o ano, troca a chave? O que continua a correr? | Regras de fim na lei, na documentação e no código |

Cada momento tem pelo menos um caso com **fonte**: ficheiro e linha, ligação ou resultado de um comando. Os imaginados contam como extra. Se um momento não se aplica, diz porquê numa frase.

Os dados reais servem para ver a forma, nunca para copiar. Na tabela e nos testes vão só dados inventados e o NIF `599999993`.

Se houver lei, esquema ou especificação, lê a secção inteira, sem `grep` nem cortes: uma pesquisa só encontra o que já sabias procurar. Aponta também os limites que ligam registos entre si: únicos, referências, somas, ordem, datas.

## 2. Dá um destino a cada caso

- **Aceita:** é normal, mesmo que raro.
- **Aceita e avisa:** é estranho, mas permitido, e corrige-se depois.
- **Pede confirmação:** é permitido, mas não se desfaz, ou a lei manda confirmar. Pára até alguém confirmar.
- **Recusa:** é errado de certeza, ou quem vem a seguir o recusaria. Recusa já, enquanto se pode corrigir.
- **Fica de fora:** escreve o limite onde quem chama o lê. Não construas proteção para um caso sem fonte.

O `AGENTS.md` já é fonte: o que vem de fora trata-se sempre como hostil, e a separação entre empresas, a numeração e a chave protegem-se sempre.

Uma dúvida da lei não se decide em silêncio: vai para `docs/duvidas-at.md`.

## 3. Testes, e só depois código

Cada fronteira tem dois testes: o caso errado, que é recusado, e o caso legítimo mais parecido, que passa. No fim, estraga o código de propósito, confirma que um teste falha, repõe o código e corre todos os testes outra vez.

Cada "nunca", "sempre" ou "pode repetir-se" que escreves tem um teste, ou sai.

A tabela vai no pull request, em como foi testado. Uma falha de segurança em código que já existe não vai: segue o `SECURITY.md`.

## Exemplo: enviar a fatura por email

| Momento | Caso | Fonte | Destino |
|---|---|---|---|
| Chega | Cliente com dois emails separados por `;` | documentação do programa antigo | aceita, envia aos dois |
| Repete | O servidor aceitou, mas a resposta perdeu-se | documentação do fornecedor | avisa "pode ter seguido", não repete sozinho |
| Segue | PDF maior do que o fornecedor aceita | limite na documentação | recusa antes de enviar |
| Acaba | Fatura anulada com envio ainda na fila | código da fila | recusa, tira-a da fila |
