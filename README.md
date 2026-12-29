# open-fatura

Programa de faturação open source, a começar por Portugal. [Read this in English](README.en.md).

> [!WARNING]
> **Não serve para passar faturas.** O open-fatura não está certificado pela Autoridade Tributária e Aduaneira (AT). Nenhuma versão que descarregues daqui, compilada ou em código, está certificada, nem vai estar. Em Portugal, quem usa um programa de faturação tem de usar um programa certificado, seja qual for o volume de negócios ([Decreto-Lei n.º 28/2019, artigo 4.º, n.º 1, alínea b)](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto_Lei_28_2019.pdf)). A [lista de programas certificados](https://www.portaldasfinancas.gov.pt/pt/consultaProgCertificadosM24.action) está no Portal das Finanças.

## Em que ponto está

O projeto começou em dezembro de 2026. Não há nada para instalar. **As respostas da AT obrigam a refazer uma parte do que aqui se descreve:** faltam mais casas decimais nos valores ([docs/duvidas-at.md](docs/duvidas-at.md)). O motor já soma as linhas de um documento e calcula o IVA. Dá os mesmos totais que as 22 faturas com IVA do SAF-T de demonstração da AT, e confirma que as 19 séries desse ficheiro, com 36 documentos assinados, estão completas e por alterar. Escreve o ATCUD e o texto do código QR, conferidos com os sete exemplos da AT. Exporta as faturas para SAF-T, validado com o esquema oficial. Também corre no browser, em cerca de 75 KB comprimidos. Quem assina os documentos é um programa à parte, o único que lê a chave. O que está neste repositório [só serve para testes](docs/assinar-e-imprimir.md), tal como o que faz os PDF. A base de dados já existe e emite faturas de formação: numera, assina e grava numa só operação, e recusa alterar ou apagar o que foi emitido. Também as anula, com o motivo e quem o fez, e emite notas de crédito e de débito. As de crédito, somadas, nunca passam o que a fatura tem. Também corrige só o IVA, quando a taxa estava errada. Emite, assina e anula recibos, com o que o cliente reteve de imposto, e nunca recebe mais do que falta. Faz o PDF de cada fatura, nota e recibo, com a marca de formação e o ATCUD. O dos testes só tem texto: em vez do código QR, leva escrito o que ele diria. Exporta um ano ou um mês para SAF-T, depois de conferir que nada foi alterado. Os recibos também vão nesse ficheiro. As pessoas entram com uma palavra-passe que só elas conhecem, e cada administrador convida quem trabalha na sua empresa. As empresas não partilham nada, nem a base de dados nem a entrada. Na aplicação, só emite, anula ou vê os dados de uma empresa quem lá trabalha e entrou. O programa que vai responder aos ecrãs serve várias empresas, deixa entrar as pessoas em cada uma, grava clientes, artigos e rascunhos, diz o que falta a um rascunho e mostra os documentos. Já há os primeiros ecrãs, para escrever, emitir, corrigir e anular uma fatura de teste, e só numa compilação para experimentar. Como está feita e o que foi medido está em [docs/base-de-dados.md](docs/base-de-dados.md). Para o desenvolveres, com dados inventados, segue os comandos no [AGENTS.md](AGENTS.md#comandos).

## O que queremos fazer

- Cada regra fiscal liga ao artigo da lei e a um teste que qualquer pessoa pode correr.
- Trazes clientes, artigos e histórico do teu programa atual por SAF-T. Se quiseres sair, levas tudo.
- O código fica à vista: podes lê-lo, corrê-lo com dados inventados e propor mudanças em issues. **Uma instalação tua não serve para a tua empresa, nem para formação.** Propusemos à AT que pedisse a assinatura das faturas reais a um serviço nosso, e ela não aceitou. Também respondeu que a formação é uma parte de programas já certificados. As respostas estão em [docs/duvidas-at.md](docs/duvidas-at.md).
- O que se faz nos ecrãs também se faz por API, menos emitir e anular: a API cria rascunhos, e é uma pessoa que os emite na aplicação.

A ordem de trabalho é esta. Uma parte só fecha quando passa a sua prova, por isso não há datas.

1. Ouvir quem passa faturas e perguntar à AT o que a lei não esclarece.
2. Provar que o motor de cálculo corre no browser. (Feito, no Chrome.)
3. Motor fiscal: cálculo, IVA, séries, assinatura, QR, ATCUD e SAF-T.
4. Documentos: faturas, recibos, notas de crédito e débito, anulações e PDF.
5. Aplicação web.
6. API, webhooks e ligações a pagamentos.
7. Auditoria de segurança externa.
8. Pedido de certificação e primeiras faturas reais. Antes disto, o programa não abre ao público, nem para experimentar.

## O que é aberto e o que é pago

**Neste repositório fica o código que é preciso para faturar, cumprir a lei, exportar e sair**, mais a API, os webhooks e as ligações a pagamentos. Há duas exceções, por causa do que a AT respondeu ([pedido 2](docs/duvidas-at.md)): o módulo que assina e os modelos que desenham as faturas. No lugar deles há [dois programas só para testes](docs/assinar-e-imprimir.md), e nada do que sai deles tem valor.

**O código não chega para passares faturas reais no teu servidor.** A AT não aceitou a forma que propusemos, e não temos outra. Só as prevemos no alojamento pago, e só depois da certificação ([dúvida 1.1](docs/duvidas-at.md)).

Queremos pagar o projeto com dois serviços, que vivem noutros repositórios, privados. Nenhum está disponível.

- **Alojamento**, com subscrição, cópias de segurança e suporte. Corre o código publicado aqui, sem alterações, com essas duas partes à parte.
- **IA**, que lê despesas, prepara rascunhos e ajuda nas cobranças. Só usa a API pública, como qualquer outro programa.

Tirando essas duas partes, nenhuma função do programa depende do código deles. O que um serviço destes precisar do programa entra aqui, para todos. Os requisitos estão em [docs/servicos-externos.md](docs/servicos-externos.md).

## Licenças

| Pasta | O que terá | Licença |
|---|---|---|
| `motor/` | Regras fiscais em Rust | Apache-2.0 |
| `conformidade/` | Exemplos e testes, para qualquer linguagem | Apache-2.0 |
| `servidor/`, `web/` e tudo o resto | A aplicação | [AGPL-3.0-or-later](LICENSE) |

Podes usar o motor em qualquer programa, também comercial. Se alterares a aplicação e a disponibilizares pela rede, tens de oferecer o código alterado a quem a usa. O que já foi publicado aqui com a AGPL continua com ela, também as versões antigas de `assinatura/` e `impressao/`, que agora só estão no histórico.

A AT diz que as versões que se descarregam não estão certificadas. Só prevemos pedir a certificação para o programa alojado por nós. Quem alterar o código não pode apresentar a sua versão como certificada.

## Participar

Lê primeiro o [CONTRIBUTING.md](CONTRIBUTING.md). Nesta fase, o que mais ajuda é contares como passas faturas hoje e onde perdes tempo. Para falhas de segurança, segue o [SECURITY.md](SECURITY.md) e não abras um issue.

O open-fatura é um projeto independente, sem ligação à AT.
