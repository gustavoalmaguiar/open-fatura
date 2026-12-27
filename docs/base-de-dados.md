# Base de dados

O código está em [`servidor/`](../servidor). Este documento diz como a base de dados está feita e porquê.

A regra geral é esta: o que nunca pode falhar está na própria base de dados. Assim, um erro na aplicação não chega para estragar um documento.

## Tabelas

| Tabela | O que guarda | Muda? |
|---|---|---|
| `companies` | Empresa, NIF, morada, fuso horário | Sim, menos o NIF |
| `users`, `memberships` | Pessoas, e o nome, o papel e o código de cada uma em cada empresa | Sim. O código nunca muda nem se reutiliza (Despacho n.º 8632/2014, 3.3.6) |
| `series` | Tipo, código, código de validação da AT, se é de IVA de caixa, último número usado | Só o último número, de um em um, e o fecho |
| `customers`, `products` | Fichas | Sim. Depois do primeiro documento, com os bloqueios do Despacho (3.3.3 a 3.3.5) |
| `drafts`, `draft_lines` | Rascunhos, que podem estar incompletos | Sim, e apagam-se |
| `documents`, `document_lines` | Documentos emitidos, com uma cópia dos dados de quem emite, do cliente, dos artigos e das taxas. Cada linha de uma nota diz que linha de que fatura corrige, e porquê | **Nunca** |
| `cancellations` | Quem anulou, quando e porquê. Uma por documento, no máximo | Nunca. Só se acrescenta |
| `audit_log` | Ações sensíveis | Nunca. Só se acrescenta |
| `integrity_failures` | Alterações encontradas em documentos emitidos | Só para fechar, com um relatório |

O estado de uma fatura calcula-se: está anulada se houver uma linha em `cancellations`. `Issuer::issue` e `Issuer::cancel` são as únicas formas de a aplicação criar documentos e anulações.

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
- **IVA de caixa numa série própria.** As faturas deste regime "devem ter uma série especial" ([Decreto-Lei n.º 71/2013](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto_Lei_71_2013.pdf), anexo, artigo 6.º, n.º 1). O regime é da série e não da empresa, porque há vendas que ficam de fora, como as feitas a consumidores (artigo 1.º, n.º 3). Escolher a série certa para cada venda fica para os ecrãs.
- **Fichas bloqueadas pelo uso.** O primeiro documento marca o cliente e os artigos. A partir daí, a base de dados aplica os bloqueios do Despacho.
- **Empresa parada.** Enquanto houver uma falha aberta em `integrity_failures`, a empresa não recebe documentos nem anulações. Só a conta que cria as tabelas a pode fechar.
- **Uma empresa de cada vez.** Cada transação diz de que empresa é, com `open_fatura.company_id`. Sem isso, não aparece nada e não se escreve nada. O valor de `open_fatura.company_id` define-se com um parâmetro, nunca no texto da consulta. Os filtros continuam a usar `current_company()`. As ligações entre tabelas incluem sempre a empresa, porque as chaves estrangeiras não obedecem a esta separação.
- **Valores exatos.** Dinheiro e quantidades estão em `numeric` sem casas fixas. Um `numeric(12,2)` arredondaria sem avisar.

## Emitir uma fatura

O número, a hora, a assinatura e a gravação estão na mesma transação. Se um passo falhar, nada fica gravado e o número não se gasta.

1. **Bloqueia o rascunho** e lê o que ele leva da empresa, do cliente e dos artigos. Se o rascunho já deu uma fatura, devolve essa fatura.
2. **Compara com o que a pessoa viu.** Quem emite envia a impressão digital do que estava no ecrã. Se alguma coisa mudou entretanto, incluindo o nome do cliente ou a unidade de um artigo, a emissão é recusada.
3. **Bloqueia a série.** Quem chegar a seguir espera. Só depois disso se lê a hora e o último documento.
4. **Confere o último documento:** a série, o número, a assinatura e o resumo do conteúdo. Se algum falhar, a empresa inteira deixa de poder emitir (Decreto-Lei n.º 28/2019, artigo 11.º, n.º 2, alínea c)).
5. **Confirma que o documento cabe no SAF-T**, antes de o assinar.
6. **Pede confirmação** se a data for futura ou o relógio estiver atrasado. A ordem verifica-se em UTC. A confirmação fica em `audit_log`.
7. **Pede a assinatura** ao programa de assinatura e confere-a com a chave pública. Confirma também que o código QR se consegue escrever.
8. **Grava.** Uma função da base de dados insere o documento e as linhas e apaga o rascunho. É a única forma de a aplicação criar um documento.

O programa de assinatura tem 5 segundos para responder. Quem espera pela série desiste ao fim de 10. Cada assinatura usa uma ligação nova, para nunca receber a resposta atrasada de outro documento.

## Corrigir uma fatura

Uma nota de crédito tira valor a uma fatura e uma nota de débito acrescenta-o. São documentos como os outros, com série, número e assinatura próprios. A fatura não muda.

Cada nota corrige uma só fatura, emitida por este programa. A referência está em cada linha, por isso as tabelas não impedem que um dia uma nota corrija várias.

**Quase tudo vem da fatura**, e não das fichas de hoje: o cliente, o artigo, a unidade, a taxa, a região e o motivo de isenção. Quem escreve a nota só escolhe a linha, a quantidade, o preço, o desconto, a descrição, o motivo, a data da entrega ou do serviço e, numa nota de crédito, se as unidades foram devolvidas.

Sem essa data, fica a da nota, como no ficheiro de demonstração da AT.

**Devolver ou baixar o preço.** São duas causas diferentes de uma nota de crédito (Código do IVA, artigo 78.º, n.º 2), e uma nota diz o que altera na fatura ([Ofício-Circulado n.º 25131/2026](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/instrucoes_administrativas/Documents/Oficio-circulado-25131-2026.pdf), ponto 2). Cada linha diz qual é, e o programa não adivinha: enquanto ninguém responder, a nota não sai. Uma devolução gasta quantidade e valor. Um desconto só gasta valor, e as unidades continuam a poder ser devolvidas, pelo que sobrar. O SAF-T não tem um campo para isto.

As regras estão numa função da base de dados, `check_correction`. A aplicação chama-a antes de pedir a assinatura, e as tabelas voltam a chamá-la ao gravar, seja qual for a conta.

| Regra | Fonte |
|---|---|
| Só se corrigem faturas, e não outras notas | [Portaria n.º 302/2016](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Portaria_302_2016.pdf), anexo I, 4.1.4.19.10.1 |
| Uma fatura anulada não se corrige, e uma já creditada por inteiro não leva mais notas de crédito | Despacho, 3.3.7 |
| As devoluções de uma linha, somadas, não passam a quantidade dessa linha. Um desconto também não se aplica a mais unidades do que essas | Despacho, 3.2.7 |
| O valor das notas de crédito de uma linha, somado, não passa o dessa linha | Despacho, 3.2.7 |
| O preço de uma nota de crédito, já com o desconto, não passa o da fatura | Despacho, 3.2.7 |
| A base e o IVA de cada taxa não passam o que resta da fatura, já com as correções de IVA | Despacho, 3.2.7 |
| Cada linha tem quantidade e muda alguma coisa: devolve unidades ou altera o preço. Sem isso, continuavam a sair notas de uma fatura já toda creditada | Despacho, 3.3.7 |
| Uma nota de débito não devolve unidades, e não tem mais do que as que ficaram com o cliente. Cobrar outras seria uma venda nova ([dúvida 7.6](duvidas-at.md)) | Despacho, 3.3.9 |
| O resumo do IVA da nota soma o mesmo que o total assinado | Regra nossa |
| A série da nota tem o mesmo regime de IVA que a fatura | Perguntas frequentes da AT, 2769 |
| A nota não tem uma data anterior à da fatura. Se for só a hora, dela ou das outras notas, pede-se confirmação do relógio | Código do IVA, artigo 78.º, n.º 1; Despacho, 3.4.3 |
| Uma fatura só se anula depois de anuladas as suas notas | Despacho, 3.3.8 |
| Uma nota só de IVA não tem mais nada, e tem cada linha uma só vez | Regra nossa |
| O IVA cobrado a mais sai numa nota de crédito, e o que falta numa nota de débito | Ofício-Circulado n.º 25131/2026, pontos 23 e 25 |
| Só se cobra a um consumidor final o IVA que faltou se alguém disser que o preço foi acordado ou anunciado sem IVA | Ofício-Circulado n.º 25131/2026, pontos 59 a 61 ([dúvida 7.14](duvidas-at.md)) |
| Uma linha com uma nota de débito não muda de taxa antes de essa nota ser anulada | Regra nossa ([dúvida 7.3](duvidas-at.md)) |
| À volta de uma correção de IVA, as datas das notas seguem a ordem em que saíram. Senão, uma devolução de janeiro usava uma taxa só corrigida em fevereiro | Regra nossa |
| À volta de uma correção de IVA, as notas anulam-se da última para a primeira, menos as de débito sobre o preço de outras linhas | Regra nossa ([dúvida 7.15](duvidas-at.md)) |

**Corrigir só o IVA.** Se a taxa estava errada, a nota corrige o imposto e não mexe no preço ([Ofício-Circulado n.º 25131/2026](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/instrucoes_administrativas/Documents/Oficio-circulado-25131-2026.pdf), pontos 23 e 25). Quem a escreve escolhe a linha e a taxa que ela devia ter, com o motivo de isenção, se for caso disso. O programa calcula o resto, e ninguém escreve o valor à mão.

Corrige-se tudo o que ainda resta da linha. A partir daí, a linha tem a taxa nova, e é essa que as notas seguintes usam. Por exemplo, uma fatura de 1000 euros a 23% devia ser a 6%:

| | Base | IVA que resta |
|---|---|---|
| Fatura | 1000 | 230 a 23% |
| Nota de crédito só de IVA, de 170 euros | 1000 | 60 a 6% |
| Devolução de metade, com 30 euros de IVA | 500 | 30 a 6% |

Cada linha da nota guarda as duas taxas, a base, o IVA a cada uma delas e as notas que já existiam. Essa lista é que diz a ordem, porque dois documentos podem ter a mesma hora. As contas estão em `vat_to_correct`. A aplicação mostra-as no rascunho, e as tabelas voltam a fazê-las ao gravar.

Nos cêntimos, cada linha leva a diferença que faz no total da sua taxa, e não o seu IVA arredondado. Se não restar mais nada à taxa antiga, sai todo o IVA que lá estava. Assim, com preços ao cêntimo, o que resta de uma fatura corrigida pode sempre ser devolvido numa só nota. Com frações de cêntimo, linhas que passam a ter taxas diferentes podem ficar com um cêntimo por creditar ([dúvida 7.1](duvidas-at.md)). Numa linha barata, a taxa pode mudar sem mudar o IVA, desde que a nota, no total, corrija pelo menos um cêntimo.

**O que o ecrã terá de perguntar ou avisar**, porque o programa não o consegue saber:
- **Se o cliente soube da correção.** Sem prova disso, ou de que o imposto lhe foi devolvido, quem emite não pode recuperar o IVA (Código do IVA, artigo 78.º, n.º 5; ofício, pontos 11 a 15 e 23).
- **Se ainda está no prazo.** O IVA cobrado a mais recupera-se em quatro anos, se a taxa estava errada, ou em dois, se foi um engano a escrever a fatura (ofício, quadro do ponto 21 e ponto 27). O programa não recusa a nota depois disso ([dúvida 7.13](duvidas-at.md)).
- **Se um cliente com NIF é um consumidor final.** O programa só o reconhece quando não há NIF.
- **Se a taxa existe** nessa região e nessa data. O programa não a compara com a lista do motor, tal como numa fatura.

**Quem espera por quem.** Duas notas sobre a mesma fatura, em séries diferentes, não se cruzam na série. Por isso, quem corrige ou anula uma fatura, ou anula uma das suas notas, bloqueia primeiro essa fatura. A ordem é sempre a mesma: rascunho, fatura, série. Só depois disso se lê o que falta creditar.

**O que a pessoa viu.** O rascunho de uma nota mostra a fatura, o que já foi creditado e que notas existem, e isso entra na impressão digital. Se entretanto sair outra nota, ou se a fatura for anulada, a emissão é recusada e mostra-se tudo outra vez.

**O que se confere.** Antes de mostrar ou emitir a nota, conferem-se a fatura e as notas que dizem corrigi-la, porque é daí que sai o que falta creditar. Se alguma foi alterada, a empresa pára. Uma nota que alguém passe para outra fatura, diretamente na base de dados, só se encontra em `Issuer::verify`. Procurá-la em cada emissão obrigava a ler a empresa inteira.

**Os cêntimos.** Cada nota arredonda a sua base e o seu IVA. Creditar uma fatura às partes pode somar mais do que ela tem, e aí a última nota é recusada até se baixar o preço. O que falta fica por creditar, e quanto mais notas, mais pode faltar. Numa fatura de 10 unidades a 1,33 euros, nove devoluções de uma unidade deixam a décima em 1,20 euros, e ficam 0,13 euros por creditar. Creditar tudo numa só nota dá sempre o valor certo.

## Anular uma fatura

Anula-se um documento que foi "invalidamente emitido". O original não pode ficar com o cliente, e uma 2.ª via tirada depois tem de dizer que está anulado ([perguntas frequentes da AT](https://info.portaldasfinancas.gov.pt/pt/apoio_contribuinte/questoes_frequentes/Pages/faqs-00082.aspx), 2764). O documento não muda e o número não volta a ser usado.

1. **Bloqueia o documento**, e antes dele a fatura, se for uma nota. Quem quiser anular o mesmo espera. A hora lê-se depois disso.
2. **Confirma quem pede.** Só um administrador da empresa anula.
3. **Confere o documento.** Se foi alterado, a empresa pára e nada se anula. Se já estava anulado, devolve a anulação que existe, mesmo que o motivo agora seja outro. Se tiver notas de crédito ou de débito por anular, recusa.
4. **Pede confirmação** de que o original não ficou com o cliente e, se o relógio estiver atrasado, de que a hora está certa. As duas ficam em `audit_log`.
5. **Confirma que o motivo cabe no SAF-T:** entre 1 e 50 caracteres, e não só espaços.
6. **Grava** a anulação e o seu registo em `audit_log`, na mesma transação, através de uma função da base de dados.

`Issuer::issue` devolve sempre o documento juntamente com a anulação, se houver. Assim, quem voltar a pedir uma fatura anulada fica a saber.

## Encontrar alterações

A assinatura da AT cobre a data, a hora, o número, o total e a assinatura anterior. Não cobre, por exemplo, o nome do cliente ou as linhas. Por isso, cada documento guarda também um resumo SHA-256 de todo o seu conteúdo, incluindo a empresa e a série a que pertence.

- **Ao emitir**, confere-se só o último documento da série. Uma nota confere também a fatura e as notas que dizem corrigi-la. Anular uma fatura ou uma nota confere as mesmas.
- **Ao pedir outra vez uma fatura já emitida**, confere-se essa fatura, porque pode ser para imprimir.
- **`Issuer::verify`** confere todos os documentos da empresa, a cadeia de assinaturas, a hora que cada série guarda do seu último documento e as anulações. Também procura documentos cuja série desapareceu, notas cuja fatura desapareceu e linhas que ficaram sem documento. Tem de correr quando a aplicação arranca, uma vez por dia e antes de exportar o SAF-T. Ainda não há aplicação que a chame.

Uma anulação também guarda um resumo do seu conteúdo, que inclui a empresa e o documento. O mesmo resumo fica em `audit_log`. Sem isso, bastava apagar uma linha para uma fatura anulada parecer válida. Assim, a verificação encontra uma anulação apagada, mudada, passada para outro documento ou inventada. A aplicação não consegue escrever esse registo sem anular.

O resumo não tem segredo. Quem conhecer o código e tiver acesso total ao servidor consegue mudar o nome de um cliente e refazer o resumo. O que a assinatura cobre, não consegue.

Para voltar a emitir depois de uma falha, é preciso repor o documento original a partir de uma cópia e fechar a falha com o relatório técnico. Se só se fechar a falha, a verificação seguinte volta a parar a empresa.

## Exportar o SAF-T

`Issuer::export_saft` escreve o ficheiro de um ano ou de um mês completo ([Portaria n.º 302/2016](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Portaria_302_2016.pdf), anexo I, 1, alíneas c) e i)). Só um administrador da empresa exporta, e só escolhe o período: não pode deixar de fora séries nem tipos de documento (Despacho, 2.6.4 e 3.3.1).

1. **Tira uma fotografia.** Tudo o que se segue lê a base de dados tal como estava nesse instante, mesmo que alguém emita ou anule entretanto.
2. **Confere a empresa inteira**, como `Issuer::verify`, e não só o período. Se alguma coisa foi alterada, a empresa pára e não há ficheiro.
3. **Escreve ao lado**, num ficheiro que acaba em `.partial` e que só o dono consegue ler. Passa duas vezes pelos documentos, porque os totais vêm antes deles, e nunca tem mais de mil em memória.
4. **Regista a exportação** em `audit_log`: quem, que período e quantos documentos.
5. **Dá o nome final ao ficheiro.** Se alguma coisa falhar antes, o `.partial` é apagado. Se o programa morrer, fica, mas nunca com o nome de um ficheiro completo.

**O que lá vai**
- Todos os documentos com data no período. Os anulados também, com o estado `A`: contam no número de documentos, mas não nos totais (4.1.1 a 4.1.3). Um documento anulado depois de exportado aparece como anulado na exportação seguinte ([perguntas frequentes da AT](https://info.portaldasfinancas.gov.pt/pt/apoio_contribuinte/questoes_frequentes/Pages/faqs-00082.aspx), 2763).
- Só os clientes, artigos e taxas que aparecem nesses documentos (2747), com os dados que lá estão, e não os das fichas de hoje.
- **Um registo por cliente com NIF** (2.2.1), com os dados da última venda do período. As notas e as faturas anuladas só contam se não houver outra: uma nota repete os dados da fatura que corrige, e uma fatura pode ter sido anulada por causa deles.
- **Um registo por cada identificação sem NIF** (2753): se o nome ou a morada mudaram, são dois. O código junta o do cliente a um resumo desses dados, como `C2-9f3a12bc45de6789`. Assim, uma fatura de antes de o cliente ter NIF não parece ter sido emitida com ele, e leva sempre o mesmo código, seja qual for o período. Não se emite nada a um cliente que tenha um código com esta forma, porque os dois não caberiam no mesmo ficheiro.
- **O tipo de um artigo** pode mudar entre documentos. Fica o da última venda.
- **O cabeçalho leva os dados de quem produz o programa**, como os documentos de formação. Assim, o ficheiro nunca parece a faturação verdadeira da empresa ([dúvida 6.2](duvidas-at.md)). Quando houver faturas reais, tem de passar a levar os da empresa.
- **O fim** é o último dia do período ou, se ele ainda não acabou, o dia de hoje. Se houver um documento com data futura, que alguém confirmou, é essa data.

O ficheiro não leva assinaturas, porque o programa não tem certificado (dúvida 6.6).

## Rascunhos

Os ecrãs gravam o rascunho enquanto a pessoa escreve, mesmo com linhas por acabar, para ninguém perder trabalho. Por isso, a base de dados aceita linhas sem artigo, quantidade, preço ou IVA. O que faltar só é recusado ao emitir.

Se dois separadores gravarem o mesmo rascunho, o último ganha. Quem vai avisar disso é um número de revisão, que sobe a cada gravação e já está no [contrato dos ecrãs](contrato.md).

Um rascunho que já foi emitido não volta a existir, mesmo que um separador esquecido o tente gravar outra vez.

## Imprimir um documento

`Issuer::print` devolve o PDF de um documento emitido. Usa só o que ficou gravado, e confere-o antes: um documento alterado não se imprime, e a empresa pára. Se o cliente mudar de morada, a 2.ª via mantém a antiga.

**Quem escreve e quem desenha.** O servidor decide todas as palavras, em `servidor/src/print.rs`. Um programa à parte, em `impressao/`, só as põe na página. Corre uma vez por documento, recebe texto e devolve o PDF. Assim, uma falha a desenhar nunca pára quem emite faturas, e o servidor não fica com as 290 bibliotecas de que o desenho precisa.

| O que aparece | De onde vem |
|---|---|
| Cabeçalho com os dados de quem produz o programa e "Documento emitido para fins de Formação" | Despacho n.º 8632/2014, 1.5 |
| Marca de água | Regra nossa |
| Tipo, número, frase de formação, ATCUD e "Página x de y" em todas as páginas, com o valor transportado e a transportar | Despacho, 2.2.11; Portaria n.º 195/2020, artigo 4.º, n.º 3 |
| Totais só na última página | Despacho, 2.2.11 |
| O número do documento e os quatro caracteres da assinatura, nunca na primeira nem na última linha | Despacho, 2.2.12 |
| A taxa de cada linha, ou o número do motivo por que não a tem | Despacho, 2.2.14 |
| A data da operação, se não for a do documento | Código do IVA, artigo 36.º, n.º 5, alínea f) |
| Numa nota, a fatura que corrige e o motivo. O motivo não é obrigatório | Código do IVA, artigo 36.º, n.º 6 |
| Numa nota de crédito, se as unidades foram devolvidas ou se só baixou o preço | Código do IVA, artigos 36.º, n.º 6, e 78.º, n.º 2 |
| Numa nota só de IVA, a taxa anterior e a corrigida. A anterior é a que a linha tinha antes desta nota, que pode não ser a da fatura | Ofício-Circulado n.º 25131/2026, exemplo 9 |
| "Consumidor final", se não houver NIF | Despacho, 2.2.5 |
| Código QR com 30 mm ou mais, com o ATCUD logo acima. Não muda depois de uma anulação | Especificações técnicas, secção 2; Portaria n.º 195/2020, artigo 4.º, n.º 3; pergunta frequente 4443 |
| "2.ª via, não é o original", em todos menos no primeiro | Despacho, 2.2.15 ([dúvida 6.11](duvidas-at.md)) |
| "DOCUMENTO ANULADO" | Pergunta frequente 2764 |

**Nunca aparece** "Processado por programa certificado", porque ainda não há certificado.

**O desenho é um só**, a preto e branco, feito por nós (Despacho, 3.2.9). A empresa ainda não pode mudar nada ([dúvida 5.4](duvidas-at.md)). O logótipo dela também não aparece, porque um documento de formação leva os dados de quem produz o programa. O cliente está à direita, a pensar na janela dos envelopes, mas ainda não o experimentámos com um.

O primeiro PDF fica em `audit_log`, e um índice da base de dados recusa um segundo original. Se a resposta se perder no caminho, o seguinte já diz que é 2.ª via, porque ninguém sabe se o cliente recebeu o outro.

**Fazer o PDF não prende nada.** Enquanto o programa trabalha, não há ligação à base de dados nem bloqueio, e o documento pode ser anulado ou corrigido. Antes de o entregar, volta a ver-se se ainda diz a verdade. Se o documento foi anulado, ou se outra pessoa já levou o original, esse PDF deita-se fora e faz-se outro. Se o programa encravar, ao fim de 20 segundos diz-se que demorou demais, e o original continua por fazer.

**Só se emite o que se consegue imprimir.** A Inter tem os alfabetos latino, grego e cirílico. Um nome em chinês, ou com um emoji, recusa-se antes de assinar, e o programa diz que letras são. O mesmo acontece a letras lidas da maneira errada, a ícones copiados de páginas web e a textos que não mostravam nada: nome, morada, descrição, unidade ou motivo. Um documento de antes desta regra continua a ter PDF, com um quadrado vazio (□) no lugar de cada letra que falta, e continua a poder corrigir-se: a nota só verifica o que ela própria acrescenta, porque o cliente e a unidade vêm da fatura, e a descrição também, se ninguém a mudar. A lista está em `servidor/src/letters.rs`, e um teste compara-a com a do programa que faz o PDF. É uma regra nossa: quem se chamar assim tem de usar o nome em letras latinas. Se já tiver documentos e não tiver NIF, o nome da ficha não pode mudar (Despacho, 3.3.4), e cria-se outra ficha.

**O que ninguém vê não se imprime.** Tabulações, marcas de direção e espaços que não partem a linha podem estar gravados, porque o SAF-T os aceita. O PDF tira-os ou troca-os por espaços normais. Um fim de linha também passa a espaço: uma descrição pode ter cem, e ocupava mais do que uma página.

O texto dos clientes nunca é código, e o desenho não lê ficheiros, rede nem relógio. O ficheiro é um PDF/A-2a: traz as letras, não tem código (Decreto-Lei n.º 28/2019, artigo 29.º) e pode ser lido em voz alta. A lei não pede esse formato. O mesmo documento dá sempre os mesmos bytes.

## Medições

Feitas em dezembro de 2026, num MacBook com M5 Pro e Postgres 18.7, sobre um milhão de documentos de 1000 empresas. As assinaturas são verdadeiras, com o programa de assinatura num processo à parte. `fsync`, `synchronous_commit` e `full_page_writes` estavam ligados, com `wal_sync_method = fsync_writethrough`. Cada ensaio durou cerca de um minuto, sozinho na máquina, e foi repetido três vezes. O valor é a média e o "±" é metade da distância entre a volta mais alta e a mais baixa.

**Estes números servem para comparar alternativas, não para prever um servidor.** Quase todo o tempo de uma emissão é a espera pelo disco, que muda de máquina para máquina.

### O código final

Medido a 26 de dezembro de 2026. Desde então, cada emissão faz mais duas idas e voltas à base de dados. Volta a medir-se quando houver contas de utilizadores.

| Situação | Metade das faturas demora até | 99 em 100 demoram até | Faturas por segundo |
|---|---|---|---|
| Uma empresa, uma de cada vez | 3,9 ms ± 0% | 4,8 ms ± 1% | 245 ± 0% |
| Muitas empresas, 32 pedidos ao mesmo tempo | 8,1 ms ± 4% | 14,6 ms ± 0% | 3961 ± 1% |
| 32 pedidos ao mesmo tempo na mesma série | 136 ms ± 0% | 171 ms ± 1% | 246 ± 0% |

Cada documento, com três linhas, ocupa cerca de 1350 bytes em tabelas e 500 em índices.

As comparações que se seguem usaram um protótipo mais simples do que o código final. Só se comparam entre si.

### Reservar o número

| Alternativa | Uma de cada vez | Série bloqueada, sem contar o disco | 32 na mesma série |
|---|---|---|---|
| Bloquear a série, várias consultas | 4,34 ms ± 12% | 0,74 ms ± 55% | 216/s ± 13% |
| Bloquear a série, uma consulta com CTE | 4,32 ms ± 11% | 0,66 ms ± 51% | 224/s ± 15% |
| **Bloquear a série, função na base de dados** | **4,00 ms ± 0%** | **0,39 ms ± 6%** | **213/s ± 15%** |
| `update … returning` | 4,02 ms ± 1% | 0,49 ms ± 12% | 230/s ± 14% |
| Bloqueio consultivo (`pg_advisory_xact_lock`) | 4,65 ms ± 21% | 0,99 ms ± 77% | 226/s ± 11% |
| Assinar antes de bloquear, várias consultas | 4,65 ms ± 21% | 0,21 ms ± 73% | 217/s ± 8% |
| Assinar antes de bloquear, função | 4,34 ms ± 11% | 0,11 ms ± 57% | 229/s ± 5% |

As diferenças entre linhas são, quase sempre, menores do que a variação entre voltas. O disco demora cerca de 3,5 ms em todas, e é ele que limita as faturas por segundo da mesma série. Com muitas empresas ao mesmo tempo, todas ficam entre 4750 e 4880 por segundo.

A função ganha quando a base de dados está noutra máquina. Com 0,5 ms de ida e volta, simulados:

| | Uma de cada vez | 32 na mesma série |
|---|---|---|
| Várias consultas | 9,93 ms | 131/s ± 0% |
| Uma consulta com CTE | 8,00 ms | não medido |
| **Função** | **6,99 ms** | **198/s ± 0%** |

### Guardar as linhas e a cópia do cliente

| | Emitir | Ler um | Exportar 100 mil | Espaço por documento |
|---|---|---|---|---|
| **Tabelas** | 4,00 ms | 0,065 ms | 0,54 a 0,62 s | 927 + 499 bytes |
| Cliente em `jsonb`, linhas em tabela | 4,00 ms | 0,065 ms | 0,54 a 0,75 s | 927 + 498 bytes |
| Tudo em `jsonb` | 4,00 ms | 0,046 ms | 0,49 a 0,53 s | 1500 + 177 bytes |

### Identificadores

| | Emitir | Escrita no registo do Postgres, por documento | Espaço por documento |
|---|---|---|---|
| **`uuidv7`** | 4,00 ms | 3,4 KB | 927 + 499 bytes |
| `uuid` aleatório | 4,00 ms | 4,3 KB | 927 + 398 bytes |
| `bigint` | 4,00 ms | 3,0 KB | 855 + 326 bytes |

### Separação entre empresas

Ler um documento demora 0,065 ms com a separação e 0,061 ms sem ela. Emitir demora o mesmo.

Há um cuidado a ter. Se uma consulta filtrar a empresa com um parâmetro, além da regra da base de dados, o Postgres conta a mesma condição duas vezes e pode escolher o índice errado. Num milhão de documentos, isso fez cada linha gravada ler 1291 documentos. Por isso, as consultas filtram com `company_id = current_company()`, tal como está escrito nas regras.

### Conferir a cadeia

| | Tempo |
|---|---|
| Só o último documento, ao emitir | incluído nos tempos de cima |
| Só as assinaturas | 1,0 s por 100 mil documentos |
| **Assinaturas e conteúdo (`Issuer::verify`)** | **6,4 s ± 1% por 100 mil documentos** |

### Exportar o SAF-T

Mede-se com `scripts/measure-export.py`. Uma empresa com 100 mil documentos num ano, em 20 séries, com 2000 clientes e 5% de anulados. Cada exportação correu num processo só dela, três vezes. O tempo inclui conferir a empresa inteira.

| | Tempo | Memória do processo | Ficheiro |
|---|---|---|---|
| Só conferir (`Issuer::verify`) | 6,6 s ± 1% | 22 MB | |
| Um mês, com 8320 documentos | 7,6 s ± 1% | 26 MB | 15 MB |
| **O ano, com 100 mil documentos** | **18,3 s ± 4%** | **33 MB** | **177 MB** |

O Postgres é o dos testes, com só 16 MB para guardar dados em memória, e a máquina tinha outros programas a gastar três núcleos. Com 128 MB, o ano demorou 16,8 s ± 1%. À mesma proporção, mil documentos demoram cerca de 0,2 s. Isso já não foi medido.

### Imprimir um documento

O programa `impressao/`, compilado para produção e corrido uma vez por documento, três vezes cada. A máquina estava ocupada com outras compilações, por isso os tempos são por cima.

| Documento | Tempo | Memória | Ficheiro |
|---|---|---|---|
| 4 linhas | 14 e 15 ms | 19 MB | 62 KB |
| 40 linhas | 23 ms | 24 MB | 92 KB |
| 200 linhas, com descrições de 200 letras | 67 e 68 ms | 63 MB | 260 KB |
| 2000 linhas, com descrições de 200 letras | 1,1 s | 460 MB | 2,7 MB |
| 2000 linhas, com 200 letras sem espaços, quatro ao mesmo tempo | 2,2 s | 611 MB | 2,8 MB |
| O mesmo, numa nota só de IVA | 3,7 s | 946 MB | 3,4 MB |

A primeira vez que o programa correu demorou 358 ms, porque ainda não estava em memória. Correm quatro ao mesmo tempo, no máximo. Por isso, um documento não pode ter mais de 2000 linhas: recusa-se antes de assinar, porque depois já não se podia encurtar, e ficava sem PDF. É uma regra nossa. Só uma nota de crédito com cada linha da fatura uma vez pode ter mais, para se poder creditar inteira uma fatura de antes desta regra. As outras notas dividem-se em várias. Quatro dos piores ao mesmo tempo gastam perto de 4 GB. O tempo máximo é de 20 segundos, para um servidor até cinco vezes mais lento. O programa ocupa 32 MB em disco.

## O que rejeitei

- **Desenhar o PDF linha a linha, com a biblioteca krilla.** Gasta 7 MB de memória em vez de 56 MB, e o programa é dez vezes mais pequeno. Mas a paginação, as quebras de linha e as etiquetas para leitores de ecrã seriam código nosso. No protótipo, o texto extraído saía com as descrições separadas dos valores. O Typst usa a krilla por dentro e faz isso tudo.
- **Reservar o número com `update … returning`.** É igualmente rápido, mas gasta o número antes de se ler a hora e o último documento. Bloquear primeiro é mais fácil de seguir.
- **Bloqueio consultivo.** Não é mais rápido e só protege contra quem também o pedir. O bloqueio da linha protege contra qualquer escrita.
- **Assinar antes de bloquear.** Com 32 pedidos na mesma série, deita fora cerca de 14 assinaturas por cada documento e escreve mais 70% no registo do Postgres, sem emitir mais faturas.
- **Várias faturas na mesma transação.** Com dez de cada vez, a mesma série chega às 1228 por segundo. É a única alternativa que muda alguma coisa, mas uma falha afetaria dez faturas em vez de uma, e nenhuma empresa pequena emite centenas por segundo na mesma série. Se um dia fizer falta, as tabelas não têm de mudar.
- **Guardar os documentos em `jsonb`.** Lê-se 0,02 ms mais depressa, o que ninguém nota, e ocupa mais 18%. Perdem-se as verificações da base de dados em cada coluna.
- **`uuid` aleatório.** Escreve mais 28% no registo do Postgres e não traz nada em troca.
- **`bigint`.** Ocupa menos 17%, mas revela quantos documentos existem no sistema e deixa adivinhar os identificadores dos outros.
- **Conferir a cadeia inteira em cada emissão.** O tempo cresceria com cada documento da série.
- **Manter abertas as ligações ao programa de assinatura.** Não se ganha tempo que se note, e uma resposta atrasada podia ir parar ao documento errado. O programa também fecha as ligações paradas há 10 segundos, e nas medições isso fez falhar emissões que esperavam pela série.

## O que isto não resolve

- **Anos fiscais que não começam em janeiro.** A exportação conta sempre com o ano civil.
- **Mudar a região do imposto.** Uma nota só de IVA fica na região da fatura, mesmo quando o motor aceitaria outra ([dúvida 7.9](duvidas-at.md)). Resta creditar tudo e faturar de novo.
- **Corrigir a taxa do que uma nota de débito acrescentou.** Anula-se a nota de débito, corrige-se a fatura e emite-se outra.
- **Creditar tudo e faturar de novo.** É a alternativa que a AT aceita para uma taxa errada, por agora sem data para acabar ([Ofício-Circulado n.º 25131/2026](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/instrucoes_administrativas/Documents/Oficio-circulado-25131-2026.pdf), pontos 65 e 66). A nota de crédito já se consegue emitir. Falta a nova fatura dizer qual é a que corrige, porque só as notas têm essa referência ([dúvida 7.16](duvidas-at.md)).
- **Anular ou creditar.** Um NIF errado ou uma venda que nunca existiu resolvem-se com a anulação da fatura (pontos 4 e 5), embora a AT também aceite por agora creditar tudo e faturar de novo (ponto 65). O programa não consegue saber o que aconteceu. Terá de ser o ecrã a perguntar.
- **Devolver uma oferta depois de tudo creditado.** Se a fatura já não tem valor, não leva mais notas de crédito, mesmo que o cliente ainda devolva uma unidade gratuita. As duas devoluções têm de ir na mesma nota ([dúvida 7.7](duvidas-at.md)).
- **Devolver pelo preço antigo.** Depois de um desconto, ainda se aceita a devolução de uma unidade pelo preço da fatura. O programa não segue o desconto de cada unidade, só garante que a soma nunca passa o valor da linha.
- **Uma nota de crédito não alcança o que uma nota de débito acrescentou.** Para o corrigir, anula-se a nota de débito (7.3).
- **Descontos por período sem fatura, faturas em papel e faturas de outros programas** ainda não se podem corrigir.
- **Quem administra o servidor pode desligar as proteções.** Também pode apagar os últimos documentos de uma série e acertar o último número, e isso não deixa rasto na cadeia. São precisas cópias fora do servidor.
- **Falta de corrente.** Os testes matam todos os processos do Postgres a meio de emissões, mas não desligam a máquina. A gravação segura no disco depende do Postgres e do disco.
- **Uma chave pública errada na configuração** faz com que todos os documentos pareçam alterados, e as empresas param. Nenhum documento se estraga, mas é preciso corrigir a chave e fechar cada falha à mão.
- **Apagar uma anulação e o seu registo em `audit_log`** faz a fatura parecer válida outra vez, sem deixar rasto. As anulações não são assinadas: a lei só prevê assinar documentos. São precisas cópias fora do servidor.
- **Cópias de segurança e recuperação** (Despacho, 2.5 e 3.1.2) ficam para um pull request próprio.
