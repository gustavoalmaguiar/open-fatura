# Base de dados

O código está em [`servidor/`](../servidor). Este documento diz como a base de dados está feita e porquê.

A regra geral é esta: o que nunca pode falhar está na própria base de dados. Assim, um erro na aplicação não chega para estragar um documento.

## Tabelas

| Tabela | O que guarda | Muda? |
|---|---|---|
| `companies` | Empresa, NIF, morada, fuso horário | Sim, menos o NIF |
| `users`, `memberships` | Pessoas, e o nome, o papel e o código de cada uma em cada empresa | Sim. O código nunca muda nem se reutiliza (Despacho n.º 8632/2014, 3.3.6) |
| `series` | Tipo, código, código de validação da AT, último número usado | Só o último número, de um em um, e o fecho |
| `customers`, `products` | Fichas | Sim. Depois do primeiro documento, com os bloqueios do Despacho (3.3.3 a 3.3.5) |
| `drafts`, `draft_lines` | Rascunhos, que podem estar incompletos | Sim, e apagam-se. Cada alteração sobe a versão |
| `documents`, `document_lines` | Documentos emitidos, com uma cópia dos dados de quem emite, do cliente, dos artigos e das taxas | **Nunca** |
| `cancellations` | Quem anulou, quando e porquê | Nunca. Só se acrescenta |
| `audit_log` | Ações sensíveis | Nunca. Só se acrescenta |
| `integrity_failures` | Alterações encontradas em documentos emitidos | Só para fechar, com um relatório |

O estado de uma fatura calcula-se: está anulada se houver uma linha em `cancellations`.

O documento fica com o identificador do rascunho de onde veio. É isso que impede que um rascunho dê duas faturas.

## Contas

| Conta | Para quê | O que não consegue fazer |
|---|---|---|
| `open_fatura_owner` | Criar e mudar as tabelas | Alterar ou apagar documentos, ver linhas sem dizer a empresa |
| `open_fatura_app` | A aplicação | O mesmo, e também escrever diretamente em documentos ou mudar o último número de uma série |

Nenhuma das duas pode ser superutilizador nem ter `BYPASSRLS`. A separação entre empresas não se aplica a essas contas, e a primeira migração recusa-as.

## Proteções

- **Só séries de formação.** `series.training` só aceita verdadeiro. Para emitir faturas reais, depois da certificação, é preciso uma migração nova.
- **Numeração sem falhas.** Um documento só entra se levar o número a seguir ao último da sua série, e é essa entrada que faz avançar a série. Vale para qualquer conta.
- **Documentos que não mudam.** Um gatilho recusa alterar, apagar ou esvaziar as tabelas, seja qual for a conta. Outro recusa juntar linhas a um documento que já existe.
- **Fichas bloqueadas pelo uso.** O primeiro documento marca o cliente e os artigos. A partir daí, a base de dados aplica os bloqueios do Despacho.
- **Empresa parada.** Enquanto houver uma falha aberta em `integrity_failures`, a empresa não recebe documentos. Só a conta que cria as tabelas a pode fechar.
- **Uma empresa de cada vez.** Cada transação diz de que empresa é, com `open_fatura.company_id`. Sem isso, não aparece nada e não se escreve nada. As ligações entre tabelas incluem sempre a empresa, porque as chaves estrangeiras não obedecem a esta separação.
- **Valores exatos.** Dinheiro e quantidades estão em `numeric` sem casas fixas. Um `numeric(12,2)` arredondaria sem avisar.

## Rascunhos

Os ecrãs gravam o rascunho enquanto a pessoa escreve, mesmo com linhas por acabar, para ninguém perder trabalho. Por isso, a base de dados aceita linhas sem artigo, quantidade, preço ou IVA. O que faltar só é recusado ao emitir.

Quem emite diz que versão do rascunho viu. Se outra pessoa, ou outro separador, o tiver mudado entretanto, a emissão é recusada. Sem isto, podia sair uma fatura diferente da que estava no ecrã, e já não se podia corrigir.

## O que a reimpressão precisa

Uma reimpressão tem de sair igual ao original (Despacho, 2.2.15). Por isso, o documento guarda tudo o que mostra: os dados de quem emite, os do cliente, o resumo do IVA e o texto dos motivos de isenção. Nas séries de formação, quem emite é quem produz o programa, e não a empresa (Despacho, 1.5).
