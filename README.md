# open-fatura

Programa de faturação open source, a começar por Portugal. [Read this in English](README.en.md).

> [!WARNING]
> **Não serve para passar faturas.** O open-fatura não está certificado pela Autoridade Tributária e Aduaneira (AT). Nenhuma versão que descarregues daqui, compilada ou em código, está certificada, nem vai estar. Em Portugal, quem usa um programa de faturação tem de usar um programa certificado, seja qual for o volume de negócios ([Decreto-Lei n.º 28/2019, artigo 4.º, n.º 1, alínea b)](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto_Lei_28_2019.pdf)). A [lista de programas certificados](https://www.portaldasfinancas.gov.pt/pt/consultaProgCertificadosM24.action) está no Portal das Finanças.

## Em que ponto está

**Não há nada para instalar.** Faturas reais, só depois da certificação e no alojamento pago. O que já funciona só emite documentos de teste, sem valor. O projeto começou em dezembro de 2026.

Já funciona, com dados inventados:

- **Contas:** soma as linhas e calcula o IVA. Dá o mesmo que [o ficheiro de demonstração da AT](docs/fontes-da-lei.md#o-que-o-ficheiro-de-demonstração-mostra). Também corre no browser.
- **Emitir:** guarda clientes, artigos e rascunhos, e diz o que falta a um rascunho. Depois numera, assina e grava numa só operação. O que foi emitido não se altera nem se apaga.
- **Anular e corrigir:** anula com o motivo e quem o fez. Emite notas de crédito e de débito, também só do IVA, se a taxa estava errada. Se a fatura saiu com o cliente errado e ele ficou com ela, credita-a e emite outra no lugar dela, num só passo, desde que ainda não tenha recibos. Os totais das notas de crédito, somados, nunca passam o da fatura.
- **Recibos:** com o que o cliente reteve de imposto. Nunca recebem mais do que falta, e também se anulam.
- **PDF:** de cada fatura, nota e recibo, com o ATCUD e a marca de formação. Aqui só tem texto, e leva escrito o que o código QR diria.
- **SAF-T:** um ano ou um mês, com os recibos, validado com o esquema oficial. Confere primeiro se nada foi alterado.
- **Pessoas e empresas:** cada pessoa entra com a sua palavra-passe, e um administrador convida quem trabalha na empresa. As empresas não partilham nada. Na aplicação, só emite, anula ou vê os dados de uma empresa quem lá trabalha e entrou.
- **Ecrãs:** para escrever, emitir, corrigir e anular uma fatura de teste, trocar por outra a que saiu com o cliente errado, ver o que falta receber, passar e anular recibos, fazer o ficheiro SAF-T, e convidar pessoas para a empresa, mudar o que podem fazer e tirá-las.

Quem assina os documentos é um programa à parte, o único que lê a chave. O que está neste repositório, tal como o que faz os PDF, [só serve para testes](docs/assinar-e-imprimir.md).

Para saberes mais:

- [as dúvidas sobre a lei](docs/duvidas-at.md), com as respostas da AT;
- [como está feito e o que foi medido](docs/base-de-dados.md);
- [os comandos para o desenvolveres](AGENTS.md#comandos), com dados inventados.

Para passar faturas, escolhe um programa da lista de cima. Conta-nos [como as passas hoje](#participar). Para ajudar, começa pelo [CONTRIBUTING.md](CONTRIBUTING.md).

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
