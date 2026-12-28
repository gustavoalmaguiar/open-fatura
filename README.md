# open-fatura

Programa de faturação open source, a começar por Portugal. [Read this in English](README.en.md).

> [!WARNING]
> **Ainda não serve para passar faturas.** O open-fatura não está certificado pela Autoridade Tributária e Aduaneira (AT). Em Portugal, quem usa um programa de faturação tem de usar um programa certificado, seja qual for o volume de negócios ([Decreto-Lei n.º 28/2019, artigo 4.º, n.º 1, alínea b)](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto_Lei_28_2019.pdf)). A [lista de programas certificados](https://www.portaldasfinancas.gov.pt/pt/consultaProgCertificadosM24.action) está no Portal das Finanças.

## Em que ponto está

O projeto começou em dezembro de 2026. Ainda não há nada para instalar. O motor já soma as linhas de um documento e calcula o IVA. Dá os mesmos totais que as 22 faturas com IVA do SAF-T de demonstração da AT, e confirma que as 19 séries desse ficheiro, com 36 documentos assinados, estão completas e por alterar. Escreve o ATCUD e o texto do código QR, conferidos com os sete exemplos da AT. Exporta as faturas para SAF-T, validado com o esquema oficial. Também corre no browser, em cerca de 75 KB comprimidos. O programa que guarda a chave e assina os documentos também já funciona. A base de dados já existe e emite faturas de formação: numera, assina e grava numa só operação, e recusa alterar ou apagar o que foi emitido. Também as anula, com o motivo e quem o fez, e emite notas de crédito e de débito. As de crédito, somadas, nunca passam o que a fatura tem. Também corrige só o IVA, quando a taxa estava errada. Emite e anula recibos, com o que o cliente reteve de imposto, e nunca recebe mais do que falta. Faz o PDF de cada fatura e de cada nota, com a marca de formação, o ATCUD e o código QR. Exporta um ano ou um mês para SAF-T, depois de conferir que nada foi alterado. Os recibos ainda não têm PDF nem vão nesse ficheiro, por isso um período que os tenha ainda não se exporta. As pessoas entram com uma palavra-passe que só elas conhecem, e cada administrador convida quem trabalha na sua empresa. Na aplicação, só emite, anula ou vê os dados de uma empresa quem lá trabalha e entrou. O programa que vai responder aos ecrãs já deixa entrar as pessoas, grava clientes, artigos e rascunhos, diz o que falta a um rascunho e mostra os documentos. Ainda não há ecrãs, e só emite numa compilação para experimentar. Como está feita e o que foi medido está em [docs/base-de-dados.md](docs/base-de-dados.md). Para experimentares, segue os comandos no [AGENTS.md](AGENTS.md#comandos).

## O que queremos fazer

- Cada regra fiscal liga ao artigo da lei e a um teste que qualquer pessoa pode correr.
- Trazes clientes, artigos e histórico do teu programa atual por SAF-T. Se quiseres sair, levas tudo.
- Podes instalar o programa no teu servidor. Falta saber em que condições a AT aceita que ele emita faturas reais assim. Já lhe perguntámos, e esta e outras dúvidas estão em [docs/duvidas-at.md](docs/duvidas-at.md). Até a AT o aceitar e o programa estar certificado, uma instalação tua só emite documentos de formação.
- O que se faz nos ecrãs também se faz por API, menos emitir e anular: a API cria rascunhos, e é uma pessoa que os emite na aplicação.

A ordem de trabalho é esta. Uma parte só fecha quando passa a sua prova, por isso não há datas.

1. Ouvir quem passa faturas e perguntar à AT o que a lei não esclarece.
2. Provar que o motor de cálculo corre no browser. (Feito, no Chrome.)
3. Motor fiscal: cálculo, IVA, séries, assinatura, QR, ATCUD e SAF-T.
4. Documentos: faturas, recibos, notas de crédito e débito, anulações e PDF.
5. Aplicação web.
6. API, webhooks e ligações a pagamentos.
7. Versão pública de teste e auditoria de segurança externa.
8. Pedido de certificação e primeiras faturas reais.

## O que é aberto e o que é pago

**Neste repositório fica todo o código que é preciso para faturar, cumprir a lei, exportar e sair**, mais a API, os webhooks e as ligações a pagamentos.

**O código pode não chegar para passares faturas reais no teu servidor.** Isso depende da AT. Por agora, só as prevemos no alojamento pago, e só depois da certificação ([dúvida 1.1](docs/duvidas-at.md)).

Queremos pagar o projeto com dois serviços, que vivem noutros repositórios, privados. Nenhum está disponível.

- **Alojamento**, com subscrição, cópias de segurança e suporte. Corre a versão publicada aqui, sem alterações.
- **IA**, que lê despesas, prepara rascunhos e ajuda nas cobranças. Só usa a API pública, como qualquer outro programa, e também a podes pagar se fores tu a alojar.

Nenhuma função do programa depende do código deles. O que um serviço destes precisar do programa entra aqui, para todos. Os requisitos estão em [docs/servicos-externos.md](docs/servicos-externos.md).

## Licenças

| Pasta | O que terá | Licença |
|---|---|---|
| `motor/` | Regras fiscais em Rust | Apache-2.0 |
| `conformidade/` | Exemplos e testes, para qualquer linguagem | Apache-2.0 |
| `servidor/`, `assinatura/`, `impressao/`, `web/` e tudo o resto | A aplicação | [AGPL-3.0-or-later](LICENSE) |

Podes usar o motor em qualquer programa, também comercial. Se alterares a aplicação e a disponibilizares pela rede, tens de oferecer o código alterado a quem a usa.

A certificação da AT, quando existir, só vale para as versões que publicarmos. Ainda não sabemos se vale também quando és tu a alojar. Quem alterar o código não pode apresentar a sua versão como certificada.

## Participar

Lê primeiro o [CONTRIBUTING.md](CONTRIBUTING.md). Nesta fase, o que mais ajuda é contares como passas faturas hoje e onde perdes tempo. Para falhas de segurança, segue o [SECURITY.md](SECURITY.md) e não abras um issue.

O open-fatura é um projeto independente, sem ligação à AT.
