# open-fatura

Open source invoicing software, starting with Portugal. [Ler em português](README.md).

> [!WARNING]
> **It can't be used to issue invoices.** open-fatura is not certified by the Portuguese tax authority (AT). No version you download from here, compiled or as source code, is certified, and none will be. In Portugal, anyone who invoices with software must use certified software, whatever their turnover ([Decree-Law 28/2019, article 4(1)(b)](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto_Lei_28_2019.pdf), in Portuguese). The AT publishes the [list of certified programs](https://www.portaldasfinancas.gov.pt/pt/consultaProgCertificadosM24.action).

## Where it stands

**There is nothing to install.** Real invoices only come after certification, and only on the paid hosting. What already works only issues test documents, worth nothing. The project started in December 2026.

This already works, with made-up data:

- **Calculations:** it adds up the lines and works out VAT. It gives the same as [the demo file of the AT](docs/fontes-da-lei.md#o-que-o-ficheiro-de-demonstração-mostra) (in Portuguese). It also runs in the browser.
- **Issuing:** it saves customers, products and drafts, and says what a draft is missing. Then it numbers, signs and saves in a single step. What was issued can't be changed or deleted.
- **Cancelling and correcting:** it cancels with the reason and who did it. It issues credit and debit notes, also for VAT alone, if the rate was wrong. If the invoice has the wrong customer, who kept it, it credits that one and issues another in its place, in one step, as long as it has no receipts yet. The totals of the credit notes never add up to more than the total of the invoice.
- **Receipts:** with the tax that the customer withheld. They never receive more than what is outstanding, and they can be cancelled too.
- **PDF:** of each invoice, note and receipt, with the ATCUD and marked as training. Here it only has text, and has in writing what the QR code would say.
- **SAF-T:** a year or a month, with the receipts, validated with the official schema. It first checks that nothing was changed.
- **People and companies:** each person signs in with their own password, and an administrator invites whoever works in the company. The companies share nothing. In the application, only people who work in a company and have signed in can issue, cancel or see its data.
- **Screens:** to write, issue, correct and cancel a test invoice, see what is still to be received, issue and cancel receipts, make the SAF-T file, and invite people to the company, change what they may do and take them out. The one for replacing an invoice is still missing.

Documents are signed by a separate program, the only one that reads the key. The one in this repository, like the one that makes the PDFs, [is only for tests](docs/assinar-e-imprimir.md) (in Portuguese).

To know more:

- [the questions about the law](docs/duvidas-at.md), with the answers from the AT (in Portuguese);
- [how it's built and what was measured](docs/base-de-dados.md) (in Portuguese);
- [the commands to work on it](AGENTS.md#comandos), with made-up data (in Portuguese).

To issue invoices, choose a program from the list above. Tell us [how you issue them today](#taking-part). To help, start with [CONTRIBUTING.md](CONTRIBUTING.md) (in Portuguese).

## What we want to build

- Every tax rule links to the article of the law and to a test anyone can run.
- You bring customers, items and history from your current software through SAF-T, the Portuguese audit file. If you want to leave, you take everything with you.
- The code stays in the open: you can read it, run it with made-up data and propose changes in issues. **An installation of your own can't be used for your company, not even for training.** We proposed to the AT that it could ask a service of ours to sign real invoices, and the AT did not accept it. It also answered that training is a part of programs that are already certified. The answers are in [docs/duvidas-at.md](docs/duvidas-at.md) (in Portuguese).
- Whatever you can do on screen, you can do through the API, except issue and cancel: the API creates drafts, and a person issues them in the application.

This is the order of work. Each part closes only when it passes its proof, so there are no dates.

1. Listen to people who issue invoices, and ask the AT what the law leaves unclear.
2. Prove that the calculation engine runs in the browser. (Done, in Chrome.)
3. Tax engine: calculation, VAT, series, signatures, QR, ATCUD and SAF-T.
4. Documents: invoices, receipts, credit and debit notes, cancellations and PDF.
5. Web application.
6. API, webhooks and payment integrations.
7. External security audit.
8. Certification request and first real invoices. Before this, the program doesn't open to the public, not even to try it.

## What is open and what is paid

**This repository has the code you need to invoice, comply with the law, export and leave**, plus the API, webhooks and payment integrations. There are two exceptions, because of what the AT answered ([request 2](docs/duvidas-at.md), in Portuguese): the module that signs and the templates that draw the invoices. In their place there are [two programs that are only for tests](docs/assinar-e-imprimir.md) (in Portuguese), and nothing they produce has any value.

**The code is not enough to issue real invoices on your own server.** The AT did not accept the way we proposed, and we have no other. We only plan them on the paid hosting, and only after certification ([question 1.1](docs/duvidas-at.md), in Portuguese).

We want to fund the project with two services, which live in separate, private repositories. Neither is available yet.

- **Hosting**, with a subscription, backups and support. It runs the code published here, unchanged, with those two parts kept separate.
- **AI**, which reads expenses, prepares drafts and helps you collect payments. It only uses the public API, like any other program.

Apart from those two parts, no feature of the application depends on their code. Whatever one of these services needs from it is added here, for everyone. The requirements are in [docs/servicos-externos.md](docs/servicos-externos.md) (in Portuguese).

## Licences

| Folder | What it will hold | Licence |
|---|---|---|
| `motor/` | Tax rules in Rust | Apache-2.0 |
| `conformidade/` | Examples and tests, for any language | Apache-2.0 |
| `servidor/`, `web/` and everything else | The application | [AGPL-3.0-or-later](LICENSE) |

You can use the engine in any program, commercial ones included. If you change the application and make it available over a network, you must offer the changed code to its users. What was already published here under the AGPL stays under it, including the old versions of `assinatura/` and `impressao/`, which are now only in the history.

The AT says that the versions people download are not certified. We only plan to ask for certification for the program hosted by us. If you change the code, you can't present your version as certified.

## Taking part

Read [CONTRIBUTING.md](CONTRIBUTING.md) first (in Portuguese; issues in English are welcome). Right now, the most useful thing you can do is tell us how you issue invoices today and where you lose time. For security problems, follow [SECURITY.md](SECURITY.md) and don't open an issue.

open-fatura is an independent project, not affiliated with the AT.
