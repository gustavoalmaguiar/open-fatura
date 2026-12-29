# open-fatura

Open source invoicing software, starting with Portugal. [Ler em português](README.md).

> [!WARNING]
> **It can't be used to issue invoices.** open-fatura is not certified by the Portuguese tax authority (AT). No version you download from here, compiled or as source code, is certified, and none will be. In Portugal, anyone who invoices with software must use certified software, whatever their turnover ([Decree-Law 28/2019, article 4(1)(b)](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto_Lei_28_2019.pdf), in Portuguese). The AT publishes the [list of certified programs](https://www.portaldasfinancas.gov.pt/pt/consultaProgCertificadosM24.action).

## Where it stands

The project started in December 2026. There is nothing to install. **The answers from the AT mean that one part of what is described here has to be redone:** the amounts need more decimal places ([docs/duvidas-at.md](docs/duvidas-at.md), in Portuguese). The engine can already add up the lines of a document and work out VAT. It gives the same totals as the 22 VAT invoices in the demo SAF-T published by the AT, and confirms that the 19 series in that file, with 36 signed documents, are complete and unchanged. It writes the ATCUD and the text of the QR code, checked against the seven examples from the AT. It exports invoices to SAF-T, validated with the official schema. It also runs in the browser, in about 75 KB compressed. Documents are signed by a separate program, the only one that reads the key. The one in this repository [is only for tests](docs/assinar-e-imprimir.md) (in Portuguese), and so is the one that makes the PDFs. The database exists and issues training invoices: it numbers, signs and saves them in a single step, and refuses to change or delete anything that was issued. It can also cancel them, with the reason and who did it, and issues credit and debit notes. Credit notes never add up to more than the invoice has. It can also correct only the VAT, when the rate was wrong. It issues, signs and cancels receipts, with the tax that the customer withheld, and never receives more than what is outstanding. It makes the PDF of each invoice, note and receipt, marked as training, with the ATCUD. The one for tests only has text: instead of the QR code, it has in writing what the code would say. It exports a year or a month to SAF-T, after checking that nothing was changed. Receipts go in that file too. People sign in with a password that only they know, and each administrator invites whoever works in their company. The companies share nothing, neither the database nor how to sign in. In the application, only people who work in a company and have signed in can issue, cancel or see its data. The program that will answer the screens serves many companies, lets people sign in to each one, saves customers, products and drafts, says what a draft is missing, and shows the documents. There are the first screens, to write, issue, correct and cancel a test invoice, and only in a build made for trying it out. How it works and what was measured is in [docs/base-de-dados.md](docs/base-de-dados.md) (in Portuguese). To work on it, with made-up data, follow the commands in [AGENTS.md](AGENTS.md#comandos) (in Portuguese).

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
