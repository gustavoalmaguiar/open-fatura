# Contribuir para o open-fatura

As regras completas estão no [AGENTS.md](AGENTS.md) e valem para pessoas e para agentes. Aqui fica o essencial para a primeira contribuição.

**Por agora, não juntamos código de outras pessoas.** A AT emite o certificado em nome de quem tem os direitos de autor do programa, e ainda não sabemos o que acontece quando são de várias pessoas ([dúvida 2.1](docs/duvidas-at.md)). Até lá, ajudas com issues: erros, regras fiscais mal lidas e a forma como faturas hoje.

As regras sobre issues e dados reais valem já. O resto é para quando voltarmos a aceitar código.

## Começa por um issue

Abre um issue antes de escrever código e espera que seja aceite. Um pull request sem issue aceite pode ser fechado sem revisão. É melhor perceber cedo que uma ideia não encaixa do que depois de a teres escrito.

Se a tua dúvida for sobre a lei, põe a ligação para o texto oficial e o artigo. Blogues, outros programas e memória não servem de fonte.

## Dados reais, nunca

Tudo aqui é público. Não envies faturas, ficheiros SAF-T, nomes, moradas ou NIF verdadeiros, mesmo que os tenhas "anonimizado" à mão. Usa dados inventados e o NIF de exemplo `599999993`.

## Commits

Cada commit precisa de três coisas:

- **Uma mensagem no formato dos [Conventional Commits](https://www.conventionalcommits.org/pt-br/v1.0.0/)**, como `fix(motor): refuse malformed numbers`. Os tipos aceites estão no [AGENTS.md](AGENTS.md#commits-e-pull-requests). O título do pull request segue o mesmo formato.
- **`Signed-off-by`.** Usa `git commit -s`. Com essa linha confirmas o [Developer Certificate of Origin](https://developercertificate.org/): escreveste o código ou tens o direito de o contribuir. Continuas a ser dono do que escreveste. Não pedimos que cedas direitos.
- **Assinatura.** O GitHub explica [como configurar](https://docs.github.com/en/authentication/managing-commit-signature-verification).

As mensagens de commit são em inglês. A documentação é em português de Portugal.

O `Signed-off-by` publica o nome e o email que tens no Git. Se não quiseres mostrar o teu email, usa o [endereço anónimo do GitHub](https://docs.github.com/en/account-and-profile/setting-up-and-managing-your-personal-account-on-github/managing-email-preferences/setting-your-commit-email-address).

## Pull requests

Antes de enviar, corre os comandos da secção [Comandos](AGENTS.md#comandos) do `AGENTS.md`, que também diz o que tens de instalar. Se mexeres em dados ou em regras fiscais, segue o [método que usamos](docs/como-trabalhamos.md). As sabotagens demoram: chega correres as que tocam no que mudaste.

Podes usar IA, desde que percebas o que envias e o saibas explicar. Não juntes linhas de atribuição a ferramentas de IA.

Ao contribuir, aceitas que o teu código saia com a licença da pasta onde está: Apache-2.0 em `motor/` e `conformidade/`, AGPL-3.0-or-later no resto. Também vai ser usado no serviço alojado pago, que corre este mesmo código, sem alterações, com a assinatura e os modelos das faturas à parte. Vê [o que é aberto e o que é pago](README.md#o-que-é-aberto-e-o-que-é-pago).
