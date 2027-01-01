# O contrato entre o servidor e os ecrãs

O que os ecrãs podem pedir, o que o servidor responde e como diz que não. Está escrito uma só vez, em Rust, em [`servidor/contract`](../servidor/contract/src/requests.rs). Os ficheiros de `web/src/contract/` são gerados a partir daí e ficam no Git, para que uma mudança se leia no pull request. O [programa que responde](servidor-http.md) já liga todos os pedidos, mas [nenhuma versão emite ainda](servidor-http.md#quem-produz-o-programa). Os [primeiros ecrãs](servidor-http.md#os-ecrãs) usam uma parte: entrar, escrever um rascunho, emitir e pedir o PDF.

| Ficheiro | O que tem |
|---|---|
| `servidor/contract/src/requests.rs` | A tabela dos pedidos: método, caminho, efeito, tipos, códigos HTTP e erros |
| `servidor/contract/src/types.rs` | Os tipos do que se envia e do que se recebe |
| `servidor/contract/src/problem.rs` | A lista completa dos códigos de erro, com o código HTTP e o texto em português |
| `servidor/contract/examples/` | Um exemplo de cada pedido e de cada erro, com dados inventados |
| `web/src/contract/` | Os tipos, uma função por pedido e os exemplos, em TypeScript. **Não se altera à mão** |
| `web/src/contract/tax.ts` | As taxas de IVA, com a região e o primeiro dia de cada uma, e os motivos de isenção. Vêm de `motor/`, que diz a lei de cada um |
| `web/src/call.ts` | Como se faz qualquer pedido. Este é escrito à mão |

Os nomes e o sentido são os do servidor. Os códigos dos campos são os de `ProblemCode`: quem juntar um num lado junta-o no outro.

Estes tipos não são os da base de dados. O resumo de um documento e a impressão digital de um rascunho dependem dos nomes de `Document` e `Draft`, em `servidor/src/`, e esses nunca mudam para agradar a um ecrã.

## Juntar ou mudar um pedido

1. Muda a tabela e os tipos em `servidor/contract/src/`.
2. Escreve o exemplo em `servidor/contract/examples/`. Um erro novo também precisa de um, em `problems/`.
3. Gera os ficheiros e corre as verificações:

```sh
UPDATE_CONTRACT=1 cargo test --locked -p open-fatura-servidor-contract
cd web && pnpm install --frozen-lockfile && pnpm check && pnpm test
```

Sem o passo 3, o teste `the_files_of_the_screens_are_up_to_date` falha.

## Regras

- **Emitir e anular só existem em `/app`.** Um pedido desses leva `effect: Issues`, e o teste `only_the_application_issues` falha se alguém o puser em `/api`, ou se lhe der outro efeito. Dos recibos, a API só pode ler: em `/api`, o mesmo teste recusa qualquer pedido de recibos que não seja um `GET`, mesmo que diga que não grava nada.
- **Um `GET` nunca muda nada.** O browser pode repeti-lo sozinho. Há uma exceção que não vem do pedido: se, ao ler, o servidor descobrir que um documento foi alterado, pára a empresa.
- **O PDF pede-se com `POST`**, porque o pedido deixa marca: só o primeiro é o original, e a resposta diz se é esse, em `is_original`. A lei manda que uma 2.ª via se identifique. Tratar como 2.ª via cada descarga seguinte é escolha nossa ([dúvida 6.12](duvidas-at.md)). Os ecrãs só o pedem quando a pessoa quer o ficheiro: nunca para pré-visualizar, nem outra vez sem ela o dizer. `original_printed`, no documento ou no recibo, diz antes se o original já saiu.
- **Uma nota nunca se mostra como fatura.** Num documento, `kind` diz o que é. Num rascunho, é uma nota se `corrects` não for `null`.
- **Dinheiro, quantidades e percentagens são texto**, como `"12.50"`. Um número é recusado.
- **O que se envia tem os campos todos, e só esses.** Um campo a mais ou em falta é recusado. Só `null` quer dizer vazio. Quem lê uma resposta ignora os campos que não conhece.
- **A forma confere-se aqui, os valores no servidor.** Um rascunho pode ter uma quantidade que não se consegue emitir. O servidor diz tudo o que está errado, com a linha e o campo, em vez de o pedido parar no primeiro erro.
- **A empresa vai no endereço**, para dois separadores com empresas diferentes nunca se confundirem. Também ao entrar, ao sair e ao mudar a palavra-passe, porque [cada empresa tem a sua entrada](duvidas-at.md):
  - **O mesmo nome em duas empresas são duas contas.** Mudar a palavra-passe numa não a muda na outra, e o ecrã di-lo.
  - **Quem não sabe o endereço da empresa** entra com o NIF dela (`signInByNif`), com ou sem espaços e `PT`. A resposta diz qual é. O que não tiver a forma de um NIF dá `invalid_fields`. Tudo o resto que não estiver certo dá `wrong_credentials`, ao fim de 2 segundos. Pode ser o NIF, o nome, a palavra-passe, ter de esperar depois de muitas tentativas, ou a empresa estar indisponível. O ecrã diz as cinco coisas, porque a resposta não pode dizer qual: era dizer quem usa o programa.
  - **`company_unavailable`** quer dizer que essa empresa não abre e que repetir não resolve. O ecrã manda avisar quem gere o programa, e não repete sozinho.
  - **`second_copy_stopped`** quer dizer que nada se grava, em nenhuma empresa, até a cópia noutra máquina voltar, nem sequer um PDF ou um SAF-T. Consultar funciona. Quem repetir usa o mesmo identificador. Só fala deste pedido: um anterior, que ficou sem resposta, ainda pode sair quando ela voltar, e o ecrã não diz que nada foi emitido.
  - **A sessão diz sempre o nome e o NIF da empresa**, também a quem tem de mudar a palavra-passe. O ecrã mostra os dois antes de a pessoa escrever uma palavra-passe nova, e na lista de empresas, porque duas podem ter o mesmo nome.
  - **`listSessions`** diz em que empresas este browser entrou, pelo nome, com as que esperam por outra palavra-passe no fim. `unanswered` são as que não responderam: não se sabe se a sessão continua. Ver a lista não renova nenhuma sessão. **`signOutOfAll`** sai de todas, e em `unanswered` ficam aquelas de onde não conseguiu sair. O ecrã di-lo pelo nome que tinha na lista, com o que fazer: fechar o browser num computador que não é seu, e tentar outra vez mais tarde.
  - **Se a empresa não existir,** a resposta é a de uma palavra-passe ou de um código errados.
- **Cada pedido diz que entrada o ecrã está a usar**, no cabeçalho `Open-Fatura-Entry`. É o `entry` que `getSession` e `signIn` respondem. Os separadores de um browser partilham o cookie, por isso a página pode ser de outra entrada. Cada pedido é recusado, com `other_entry` e sem fazer nada, se a entrada não for a do cookie.
  - **Vale também para ler** e para pedir o PDF, que só na primeira vez é o original.
  - **É uma entrada, e não uma pessoa.** Quem sai e volta a entrar tem outra. Mudar a palavra-passe também dá outra. **Toda a resposta que muda o cookie traz o `entry` novo**, e o ecrã passa logo a usá-lo. Nem usar um código nem o passar do tempo o mudam.
  - **Não é segredo.** Não serve para entrar, e dele não se chega ao cookie. Mesmo assim, não aparece nos registos.
  - **Só não o levam** `getInstallation`, `signIn`, `signInByNif`, `getSession`, `listSessions`, `aboutCode` e `redeemCode`, que não precisam de sessão ou servem para a ver, e `signOutOfAll`, que só pode fazer sair.
  - **Nada se abre por ligação direta**, porque um endereço aberto pelo browser não leva cabeçalhos. Um ficheiro, como o PDF, pede-se com `fetch`.
  - **Só vale em `/app`.** Quando houver `/api`, não usa o cookie nem este cabeçalho: cada pedido traz a sua credencial, e nenhum separador a partilha.
  - **Depois de `other_entry`, o ecrã nunca repete sozinho com a entrada nova.** Guarda o que a pessoa escreveu, lê a sessão e mostra o nome com que está agora. Se for o mesmo, continua com a entrada nova. Se for outro, é a pessoa que decide se continua com ele ou se entra com o seu.
- **Quem cria escolhe o identificador** (UUID). Repetir o pedido não cria dois.
- **Gravar ou apagar um rascunho, gravar um cliente ou um artigo, mudar ou retirar uma pessoa e mudar a empresa leva a revisão que se leu**, em `If-Match: "3"`. Para criar, leva `If-None-Match: *`, que as pessoas e a empresa recusam, porque não se criam assim. Se outra pessoa gravou entretanto, a resposta é 412 e nada se grava. A impressão digital serve só para emitir, porque também muda quando se corrige a morada do cliente.
- **Depois de um 412, o ecrã só pergunta o que for preciso.** O servidor recusa sempre, e quem junta as duas versões é o ecrã:
  1. Lê a versão atual.
  2. Se faltou a resposta a um pedido anterior e o que lá está é o que esse pedido enviou, ninguém mais mexeu: segue com a revisão nova, sem perguntar nada. Sem isto, quem corrigisse mais alguma coisa depois de perder uma resposta era recusado pela sua própria alteração. Um código que foi a `null` conta como igual, porque foi o servidor que o escolheu.
  3. Se não, compara campo a campo três versões: a que a pessoa leu, a que ela escreveu e a atual. Se só uma das duas últimas for diferente da que se leu, fica essa. Se forem ambas, e não disserem o mesmo, escolhe a pessoa. A morada, a localidade, o código postal e o país contam como um só campo, para não sair uma morada que ninguém escreveu. As linhas de um rascunho também.
  4. Grava com a revisão que acabou de ler. Se vier outro 412, recomeça.
- **Repetir um pedido que já resultou volta a resultar.** Gravar outra vez o mesmo conteúdo, apagar um rascunho já apagado, emitir o mesmo rascunho ou o mesmo recibo, ou anular outra vez é um sucesso. Pedir outra vez um código para a mesma pessoa também resulta, mas o código é outro e o anterior deixa de servir. Há três exceções:
  - **Usar um código** (`redeemCode`): só serve uma vez. Se a resposta se perder, o ecrã tenta entrar com o nome e a palavra-passe escolhidos.
  - **Mudar a palavra-passe:** se a resposta se perder, o ecrã tenta entrar com a nova e, se não der, com a antiga.
  - **Pedir o PDF:** o segundo já não é o original, mesmo que o primeiro nunca tenha chegado.
- **Nada pode falhar depois de o que se pediu estar feito.** Por isso, gravar um rascunho devolve só o identificador, a revisão e a hora, que saem da mesma transação. Usar um código devolve só o nome de entrada, e mudar a palavra-passe só a entrada nova: o ecrã pede a seguir o que lhe faltar. Mudar uma pessoa ou a empresa devolve só a revisão nova.
- **Uma ficha só sobe de revisão quando alguém muda alguma coisa nela.** Um documento bloqueia parte da ficha sem a mudar, por isso não estraga o trabalho de quem a tem aberta. Gravar o que já lá está também não a sobe. Se a resposta se perder, o mesmo pedido volta a resultar, desde que ninguém tenha mudado a ficha entretanto. O mesmo identificador com outro conteúdo, ao criar, é 412. Um identificador que só exista noutra empresa conta como se não existisse. O código pode ir a `null`, e o servidor escolhe um. A morada que não se conhece também vai a `null`. O mesmo com `is_taxable_person`, que diz se o cliente é sujeito passivo de IVA: `null` é "não se sabe". Como o pedido leva os campos todos, o ecrã envia o que leu, para não apagar o que outra pessoa escreveu.
- **Quem só lê** (`reader`) recebe `not_allowed` em tudo o que grava ou emite, e ao pedir a proposta de uma linha. Pode pedir o PDF e validar um rascunho, mas não [uma fatura no lugar de outra](#uma-fatura-no-lugar-de-outra). Vê a ficha inteira de um artigo, com `usual`: um contabilista é quem pode dar por um IVA errado.
- **Só um administrador vê e gere as pessoas** e muda os dados da empresa. Os outros recebem `not_allowed`, também ao ler a lista. O seu próprio papel e o seu código estão na sessão, e o código de quem emitiu está em cada documento.
- **Quem escreveu um rascunho vem da sessão**, e nenhum pedido o pode dizer. Nos rascunhos antigos, `created_by`, `changed_by` e `changed_at` são `null`, e o ecrã diz "não se sabe quando". Nunca mostra outra data no lugar dessa.
- **Quem tem de mudar a palavra-passe** recebe `must_change_password` em tudo, menos ao ler a sessão, ao mudá-la e ao sair.
- **Códigos de acesso e palavras-passe vão no corpo**, nunca no endereço, e não aparecem nos registos. A sessão só existe no cookie. Um código novo só está na resposta a quem o pediu (`NewCode`), e nenhum outro pedido o volta a mostrar.

### Escrever uma linha

`proposeLine` diz o que uma linha nova com um artigo provavelmente leva, para quem fatura não escrever outra vez o que já escreveu. Não grava nada. O ecrã preenche a linha com a proposta, à vista, e a pessoa muda o que quiser.

`price_options` e `vat_options` são listas:

| Quantos vêm | O que o ecrã faz |
|---|---|
| Nenhum | Deixa o campo vazio. Pode oferecer-se para gravar na ficha o que a pessoa escrever, e só o faz se ela o disser |
| Um | Preenche-o, e diz de onde veio |
| Dois | **Não escolhe.** Mostra os dois, com a origem de cada um, e a pessoa escolhe com um toque |

- **De onde vem.** `source` é `last_sale`, a última venda desse artigo a esse cliente, ou `record`, a ficha do artigo. A venda está em `sale`, e o ecrã mostra o número e a data da fatura. Da ficha, mostra o dia em que mudou, em `changed_on`, e o preço e o IVA têm cada um o seu. Diz só a origem e a data: "mudou depois" fazia parecer que essa é a certa. `changed_on` vem `null` se a ficha nunca disse outra coisa, porque não se guarda quando foi preenchida pela primeira vez. Se alguém apagou o valor e escreveu outro mais tarde, é o dia em que o apagou. A venda do preço pode ser mais antiga do que a do IVA: uma oferta, ou uma venda cujo preço uma nota corrigiu, não serve de preço, mas diz o IVA do cliente.
- **As duas datas.** `date` é a do rascunho, e decide se um motivo de isenção ainda se aplica, como ao validar. `tax_point_date` é a da linha, e decide a taxa. Ambas podem ir a `null`.
- **Vêm dois** quando alguém mudou a ficha depois da última venda, e ela diz outra coisa. Preencher uma ficha vazia não é mudá-la. O preço dessa venda pode ter sido combinado com o cliente, e só uma pessoa sabe se o aumento também é para ele. A taxa também nunca muda em silêncio. A venda seguinte passa a ser a mais recente, e já não se pergunta outra vez.
- **Sem IVA, a pessoa confirma sempre.** O ecrã escreve a menção completa, de `exemption_mention`, e a origem dela, que é a fatura ou a ficha. Um código como `M10` não diz nada a quem está a faturar. O programa só sabe até quando a lei teve cada motivo, e o resto pergunta-o:
  - **Artigo 53.º (`M10`).** Quem está neste regime é a empresa, em tudo o que vende, por isso basta uma pergunta em cada fatura. O programa não sabe quanto ela já vendeu, e uma pergunta sozinha convida a dizer que sim. O limite aparece ao pé dela, com o ano da data da fatura e o anterior:

    > **Continua isento pelo artigo 53.º?** Já não está se vendeu mais de 15 000 € em 2025, ou se, com esta fatura, passa os 18 750 € em 2026.

    | Vendas em Portugal | Quando passa a haver IVA | Código do IVA |
    |---|---|---|
    | Mais de 15 000 € no ano anterior | Desde 1 de janeiro deste ano | [53.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/artigo-53-o-do-civa.aspx), n.º 1, e [58.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva58.aspx), n.º 2 a) e n.º 4 a) |
    | Mais de 18 750 € neste ano, que são os 15 000 € e mais 25% | Desde esse momento, e a fatura que passa o limite já o leva ([Ofício-Circulado n.º 25062/2025](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/instrucoes_administrativas/Documents/Oficio_circulado_25062_2025.pdf), secção C.1) | 58.º, n.º 2 b) e n.º 4 b) |

    Quem exporta também sai do regime (53.º, n.º 1, e 58.º, n.º 2 c)). Lemos os dois artigos a 29 de dezembro de 2026, com a redação do Decreto-Lei n.º 35/2025, e o Orçamento do Estado para 2027 não lhes toca. **Se um destes valores mudar, muda-se aqui e na frase do ecrã.**
  - **Qualquer outro motivo.** Pode servir para uma linha e não para a seguinte, como na autoliquidação. Cada motivo tem a sua pergunta, que mostra as linhas abrangidas. Se entrar mais uma linha com esse motivo, falta confirmar essa.
  - **Mudar o cliente ou uma data apaga todas as respostas**, incluindo a do artigo 53.º: o ano pode ser outro.
- **O desconto da última venda** está em `sale.discount_percent`, à parte. Se não for zero e o preço for o dessa venda, o ecrã oferece "Aplicar também o desconto de 10%". Nunca o aplica sozinho.
- **A quantidade** também vem em `sale`, para a pessoa perceber um preço fora do normal, como o de mil unidades.
- **`vat_percent` a `null`** é uma venda para outro país, cuja taxa o programa não conhece. O ecrã pede-a.
- **`ended_exemption`** é um motivo de isenção que a lei já não tem na data do rascunho. Só vem quando é por causa dele que a proposta muda, ou que não há nenhuma. Não vem em `vat_options`, onde só pode ficar o que diz a outra origem. O ecrã diz qual era.
- **Se a unidade do artigo mudar**, o preço da venda anterior não se propõe, porque uma hora não é um dia. O da ficha apaga-se ao gravar, a não ser que a pessoa escreva outro ao mesmo tempo. A resposta traz o que saiu em `dropped_price`, e o ecrã diz: "O preço de 60 € era por hora, e foi retirado. Escreva o novo."
- **A ficha recusa os motivos que dependem de quem compra** (`depends_on_customer`): a autoliquidação, as vendas para fora do país e as regras do artigo 6.º do Código do IVA. Senão, propunham-se também a um consumidor final. Escolhem-se na linha, e a partir daí vêm da última venda. Quais são vem em `depends_on_customer`, em cada motivo de `tax.ts`: o ecrã só propõe guardar os outros na ficha.
- **Se o dia mudar depois**, a taxa também pode mudar. O ecrã pede outra vez a proposta, ou calcula a taxa com a mesma tabela. O que a pessoa já escreveu fica como está.
- **Em `saveProduct`, `usual` a `null` deixa tudo como está**, para um ecrã que não o mostre. Para apagar, cada campo vai a `null`.

De onde vem cada valor, e que vendas não contam, está em [base-de-dados.md](base-de-dados.md#o-preço-e-o-iva-habituais).

### Procurar um cliente ou um artigo

**Cada cliente aparece com o NIF e a localidade**, também quando o nome é exatamente o que se escreveu. "João Silva" e "Joana Silva" leem-se depressa demais, e há clientes com o mesmo nome. Se um dos dois faltar na ficha, o ecrã diz "sem NIF" ou "sem localidade", em vez de deixar o lugar vazio.

Se nada tiver o que se escreveu, `listCustomers` e `listProducts` devolvem os nomes parecidos, com `approximate: true`. O ecrã escreve por cima: "Não há «oficna». Parecidos:". Nunca escolhe um sozinho, nem com a tecla Enter: faturar ao cliente errado não se desfaz. Oferece também criar uma ficha nova.

Os parecidos vêm todos numa página, 10 no máximo. O que tem algarismos, como um NIF, um código ou uma medida, nunca se adivinha: se não bater certo, a resposta vem vazia. Que erros se aceitam está em [base-de-dados.md](base-de-dados.md#fichas-de-clientes-e-artigos).

**Limite conhecido:** com um erro numa palavra, alguns números certos também não se encontram. Acontece quando o nome tem vários e, por acaso, os pedaços de dois somam 9 algarismos, como num telefone: em `Hospedaria 101 912 345 678`, lê-se 101912345. O mesmo se passa com `2026 - 12345` e `2026/123`, e ao escrever na pesquisa um código antes de um NIF com espaços. Sem erros nas palavras, encontram-se todos, desde que cada número esteja escrito como na ficha. Guardar também cada pedaço sozinho resolvia isto, mas um telefone a que faltasse um pedaço passava a encontrar alguém. Experimente só o nome, ou só o número.

### O preço e a taxa que um artigo tem agora

Quem vende não é obrigado a preencher a ficha. Por isso, `listProducts`, `getProduct` e `saveProduct` dizem de cada artigo, além do que está na ficha (`usual`), o que vale agora: `price` e `vat`.

| `source` | De onde vem | `sold_on` |
|---|---|---|
| `record` | Da ficha, que ganha sempre | `null` |
| `last_sale` | Da última venda, a qualquer cliente, se a ficha não o disser | O dia da fatura |

Vêm a `null` se ninguém souber. O preço é sem IVA e antes do desconto. Os dois podem vir de vendas diferentes: uma oferta diz a taxa, e não o preço.

- **Não é o que uma linha propõe.** `proposeLine` é para um cliente, e nunca usa o que outro pagou. Isto é sobre o artigo, para quem o procura ou o corrige.
- **Uma venda sem IVA por causa de quem comprou**, como a autoliquidação ou uma exportação, não diz a taxa do artigo. A taxa de outro país também não.
- **Sem taxa quer dizer duas coisas, e o ecrã distingue-as.** Se `vat` vier a `null`, o artigo nunca se vendeu, ou só se ofereceu sem IVA. Se vier com `vat_category` a `null`, já se vendeu, e `source` diz porque é que não se sabe:

  | `source` | O ecrã diz |
  |---|---|
  | `buyer` | "Só se vendeu sem IVA por causa do cliente. Escreva a taxa para os outros." |
  | `abroad` | "Só se vendeu com a taxa de outro país, ou sem IVA por causa do cliente. Escreva a taxa para os outros." |
- **Se a unidade mudou desde a venda**, `price` vem a `null`, porque uma hora não é um dia.

### Ver os artigos de cada taxa

`listProducts` com `vat_category` mostra só os artigos cuja `vat` é essa: `NOR`, `INT`, `RED`, `ISE` ou `NS`. Com `none`, mostra os que não têm nenhuma, já se tenham vendido ou não. Junta-se à pesquisa, e a página seguinte pede-se com os mesmos `q` e `vat_category`.

**A ordem é a da descrição, com qualquer filtro.** Gravar outra taxa não muda um artigo de sítio na lista de todos. Na de uma taxa, deixa de lá estar, e a página seguinte continua de onde ia.

**Os parecidos só aparecem se o que se escreveu não existir em taxa nenhuma.** Quem procura "carvalho" na taxa reduzida, e só o tem na normal, recebe uma lista vazia. O ecrã não pode dizer "Não há «carvalho»": diz que não há nenhum nesta taxa, e oferece procurar em todas.

`countProducts` diz quantos artigos há em cada taxa. Leva o mesmo `q` da lista, e os números são os dela, também quando só há parecidos. Uma taxa sem nenhum artigo não vem.

- **É um pedido à parte**, porque lê as vendas de todos os artigos que encontrar. A lista também serve a linha de uma fatura, que a pede enquanto se escreve e não precisa da conta. O ecrã pede-a ao abrir, quando a pesquisa mudar, e depois de gravar uma ficha.
- **Não diz quantos faltam ver.** O programa não guarda que fichas alguém já viu.

Vê isto quem já vê a lista de artigos, incluindo quem só consulta.

### O email de um cliente

`getCustomerEmail` diz onde o cliente recebe documentos, e o que respondeu. Não vem na ficha nem nas listas.

**Com um endereço, o ecrã pergunta sempre:** "O cliente aceitou receber as faturas por email?"

| Resposta | `answer` |
|---|---|
| Disse que sim | `word` |
| Escreveu-o | `writing` |
| Está no contrato | `contract` |
| Não quer | `refused` |
| Ainda não perguntei | `not_asked` |

- **"Ainda não perguntei" não é um não.** É o que fica escolhido enquanto ninguém disser outra coisa, e o ecrã volta a perguntar antes de enviar alguma coisa. Nunca escolhe sozinho uma das três primeiras. Quando alguém muda o endereço, volta a esta.
- **Ao pé do campo, o ecrã diz:** "Vai também no ficheiro de faturação (SAF-T), como a morada." A [lei pede-o](base-de-dados.md#o-email-do-cliente).
- **`revision` é a do email, e não a da ficha.** Enquanto for `null`, o primeiro pedido leva `If-None-Match: *`.
- **Gravar o mesmo não regista nada.** Carregar no botão sem mudar nada não é outro acordo, e não fica em nome de quem carregou.
- **Com `is_from_a_copy`, não se envia nada.** O ecrã diz: "Este email vem de uma cópia de segurança. Ainda está certo, e o cliente ainda o aceita?" Se sim, grava o mesmo. É o único caso em que isso fica registado.
- **`listCustomerEmails` mostra tudo o que já se gravou**, com quem e quando. Também para quem só lê, porque é um contabilista quem o mostra à AT. Onde vier `erased`, o endereço estava lá e alguém o apagou.

**Se um cliente pedir para lhe apagarem o email:**

1. Tira-se da ficha, com `email` e `answer` a `null`.
2. Se ele nunca o aceitou, ou se era de outra pessoa, o ecrã oferece apagá-lo também do histórico (`eraseCustomerEmail`), com a razão.
3. Se o aceitou, fica (`email_was_accepted`). O ecrã dá as palavras para lhe responder: "O seu email já não se usa. Fica guardado só o registo do que combinámos, enquanto a lei o pedir. Fica também para onde enviámos cada documento, porque a lei nos manda guardar os documentos e os seus registos durante 10 anos. Depois disso, pode pedir-nos que o apaguemos."

### Enviar um documento por email

`getDocumentEmails` diz o que seguia agora (`next`), o que o impede (`problems`) e o que já seguiu (`sent`). Para um recibo é igual, com `getReceiptEmails`. Lê-se ao abrir o documento. Não faz nenhum PDF, por isso o original continua por sair.

**Antes de enviar, o ecrã mostra o endereço inteiro, ao lado do nome do cliente**, a mensagem tal como ele a vai ler, e se o PDF é o original.

| O que o cliente vê | De onde vem |
|---|---|
| **De:** "Empresa de Exemplo, Lda." e um endereço | O nome é o da empresa. O endereço é o de quem aloja o programa. Com o da empresa, o servidor do cliente podia tomar a mensagem por falsa |
| **Responder a** | O email da empresa, em [Dados da empresa](#dados-da-empresa) |
| **O texto** | Está em baixo |

**O texto da mensagem** faz-se no servidor, e vem em `text`. Leva sempre estas partes, por esta ordem:

1. "Em anexo, a fatura FT A/7, de Empresa de Exemplo, Lda., NIF 599999993." O NIF vai porque um endereço desconhecido a pedir dinheiro parece uma burla. Uma 2.ª via diz que o é.
2. O valor, e o que falta pagar: "Total: 123,00 €, por pagar.", "Total: 123,00 €. Falta pagar 50,00 €." ou "Total: 123,00 €. Não falta pagar nada.", que também serve se foi creditada. Uma fatura-recibo diz "já pago", um recibo "Recebemos 123,00 €", e uma nota de crédito "Creditámos-lhe 23,00 €".
3. "Se tiver alguma dúvida, responda a esta mensagem."
4. "Se não era para si, avise-nos, respondendo, e apague-a."

Numa nota de crédito, a terceira é outra: "Precisamos que responda a esta mensagem com estas palavras: Confirmamos a receção da nota de crédito NC A/2." Num documento de formação, a mensagem começa por dizer: "Isto é um teste. Não pague nada."

**Um documento de formação nunca vai para o cliente.** Vai para o email da própria empresa, com `is_test`. É o servidor que o decide, e nenhum pedido o muda. O botão diz que envia um teste, e para que endereço. O resto pede-se como se fosse para o cliente, para quem experimenta ver o caminho inteiro.

**Porque não se pode enviar,** e o que o ecrã oferece. Vêm todas de uma vez:

| Código | O que se faz |
|---|---|
| `no_mail_server` | Descarrega-se o PDF, e a pessoa envia-o da sua caixa |
| `company_without_email`, `company_email_from_a_copy` | Um administrador escreve-o, ou confirma-o, nos [dados da empresa](#dados-da-empresa). Quem emite pede-lho, e entretanto descarrega o PDF |
| `no_customer_record` | É de um consumidor final, sem ficha. Descarrega-se o PDF |
| `customer_without_email`, `customer_not_asked`, `email_from_a_copy` | Abre-se a [ficha](#o-email-de-um-cliente), e volta-se aqui |
| `customer_refused` | Entrega-se o papel. O cliente tem de aceitar ([Código do IVA](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva36.aspx), artigo 36.º, n.º 10) |
| `cancelled_is_not_sent` | Foi anulado, e já não conta |
| `recovered_is_not_sent` | O programa ainda não faz o PDF de um documento recuperado |
| `still_sending` | Alguém o está a enviar. Espera-se um minuto |

**Ao enviar:**

- **O ecrã escolhe o `id` quando a pessoa carrega em enviar**, e guarda-o até saber o que aconteceu. Repetir o pedido com o mesmo nunca envia outra vez: diz só o que aconteceu a esse, mesmo que entretanto alguma coisa tenha mudado. Para tentar de novo depois de `refused` ou de `unknown`, escolhe outro.
- **O pedido leva o `fingerprint` do que a pessoa viu:** o endereço, o texto, para onde vão as respostas, se era o original e o que já tinha seguido. Se alguma dessas coisas mudou, ou se o documento foi anulado, responde `email_changed` e nada segue.
- **Um endereço usado pela primeira vez confirma-se, e outra vez depois de alguém o marcar como engano** (`is_new_address`, `address_confirmed`). O ecrã diz: "Confirme que este endereço está certo." Sem isso, `address_not_confirmed`. É a única coisa de `next` que não conta para o `fingerprint`: senão, o primeiro envio obrigava a rever todas as outras faturas já abertas para o mesmo cliente.
- **A resposta pode demorar até 40 segundos, mais o tempo de fazer o PDF, e ninguém tem de esperar.** O envio continua mesmo que a pessoa mude de página ou feche o browser. O ecrã di-lo, e deixa seguir para a fatura seguinte. O resultado fica em `sent`, para quem voltar.
- **Só seguem dois ao mesmo tempo em cada empresa, e quatro no programa todo.** O seguinte recebe logo `try_again`, e repete-se com o mesmo `id`. Repetir um que já ia a caminho diz o que se sabe dele. Enquanto o primeiro ainda faz o PDF, a resposta também pode ser `try_again`: repete-se com o mesmo `id`, e nunca segue duas vezes. Assim, um servidor de email que não responde nunca pára quem está a emitir.
- **Depois de a mensagem sair, nenhum erro diz que ela não seguiu.** Se a base de dados falhar nesse momento, a resposta é na mesma `200`, com `unknown`.
- **Se falhar, a fatura está emitida na mesma**, e o ecrã começa por aí.

| `outcome` | O que o ecrã diz |
|---|---|
| `accepted` | "O servidor de email aceitou a mensagem às 10:15. Não sabemos se chegou. Se o endereço não existir, este programa não o sabe: pergunte ao cliente." Nunca "entregue" nem "lida" |
| `refused` | "Não seguiu", e o que fazer, segundo `because`: `address`, corrige-se a ficha ou, num teste, o email da empresa, que foi para onde seguia; `later`, tenta-se mais tarde; `message`, descarrega-se o PDF; `installation`, avisa-se quem gere o programa, com `detail`. Se era o original, continua por entregar |
| `unknown` | "Pode ter seguido. Pergunte ao cliente se o recebeu. Se não o recebeu, envie outra vez: segue como 2.ª via." Já não muda, nem quando o servidor de email o tinha recusado e o programa não chegou a gravá-lo |
| `sending` | "A enviar." Passado um minuto, passa a `unknown` |

**O envio, sozinho, não dá direito a recuperar o IVA de uma nota de crédito.** A empresa tem de poder mostrar que o cliente a conheceu, ou que recebeu o imposto de volta ([Código do IVA](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva78.aspx), artigo 78.º, n.º 5). Basta que ele responda ao email a confirmar aquele número. Se não disser nada, não conta ([ofício](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/instrucoes_administrativas/Documents/Oficio-circulado-25131-2026.pdf), exemplo 2 e ponto 14). O ecrã avisa: "Guarde a resposta do cliente a confirmar que recebeu esta nota, ou o comprovativo de que lhe devolveu o dinheiro, com o número da nota. Este programa não os vê."

**Depois de repor uma cópia de segurança**, `may_have_been_sent` diz que o documento pode ter seguido sem que o programa o saiba. O ecrã di-lo, mesmo com `sent` vazio: "Este documento pode já ter sido enviado, antes de a cópia ser reposta."

**Se foi para a pessoa errada**, quem enviou lê: "Avise já um administrador: há um prazo de 72 horas. Depois, corrija o email na ficha e envie ao cliente certo. Ele recebe uma 2.ª via." O programa não volta a dar o original ([dúvida 6.11](duvidas-at.md)). Só um administrador marca o envio (`markEmailMistake`), e o ecrã diz-lhe então:

> "Já não é possível fazer voltar a mensagem. Contacte quem a recebeu e peça que a apague. Se isto puder prejudicar alguém, tem 72 horas para avisar a CNPD, contadas desde que o soube. Se o risco para o seu cliente for elevado, avise-o também, sem demora. Aponte o que se passou e o que fez."

**Cada envio guarda o endereço até `erase_from`:** dez anos completos depois do ano do documento ou, num engano, três anos depois de alguém o marcar. A partir desse dia, um administrador pode apagá-lo (`eraseSentAddress`), e o ecrã propõe-lho. O de um engano também se apaga antes, com `before_the_day` a `true`. Sem isso, responde `too_soon_to_erase`. O dos outros, antes do dia, responde sempre `not_a_mistake`, com a data. O resto do registo fica.

### Um cliente que só dá o NIF

Um particular pode pedir o NIF na fatura e não dizer mais nada. O NIF tem então de lá estar ([Código do IVA](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva36.aspx), artigo 36.º, n.º 16), e o nome e a morada só são obrigatórios para um sujeito passivo (n.º 5, alínea a)). O número não diz qual dos dois é: quem trabalha por conta própria usa o NIF de pessoa.

**Por isso, a pergunta vai nas escolhas.** Quando alguém procura um NIF e nenhuma ficha o tem, a lista oferece duas:

| O que o ecrã diz | O que faz |
|---|---|
| "Particular: usar só o NIF 123 456 789" | `saveCustomer` com o NIF, `is_taxable_person` a `false` e o resto a `null`. Fica logo escolhido |
| "Empresa ou atividade: juntar nome e morada" | Abre a ficha, com o NIF já escrito e `is_taxable_person` a `true` |

- **Com um NIF que começa por 5, 6 ou 9, só se oferece a segunda**, com as palavras "Juntar nome e morada". Os das pessoas começam por 1, 2, 3 ou 4 ([Decreto-Lei n.º 14/2013](https://files.diariodarepublica.pt/1s/2013/01/01900/0054200548.pdf), artigo 4.º, n.º 2), e "Particular" era a palavra errada. Nos que começam por 7, que podem ser de uma herança (artigo 16.º), e nos outros, ficam as duas. É só o que o ecrã oferece: o servidor não recusa nenhum por causa do primeiro algarismo.
- **`name` a `null` só se aceita com um NIF e com `is_taxable_person` a `false`.** Sem NIF, com `999999990` ou para uma empresa, a resposta é `required` em `name`. Se só faltar saber se é uma empresa (`is_taxable_person` a `null`), é `name_unless_private`, que diz as duas saídas: escrever o nome, ou escolher "Particular".
- **Um NIF com um engano é outra pessoa**, e aqui nada mais diz quem é. `saveCustomer` avisa com `nif_check_digit`, mesmo sem país. O ecrã mostra o aviso antes de seguir: depois da primeira fatura, o NIF já não muda.
- **`customer_without_name` é um aviso para mostrar, e não para confirmar.** O nome é obrigatório no SAF-T, e o programa tem de dizer que ninguém o preencheu (Despacho n.º 8632/2014, 3.4.1). Vem na ficha e em `checkDraft`, em todas as vendas a estes clientes, e nunca em `to_confirm`. O ecrã mostra-o sempre por baixo do cliente, também depois de o ter mostrado antes, e não o conta nas coisas a conferir.
- **Onde o nome vier a `null`, o ecrã mostra "NIF 123 456 789"**, com o NIF que vem ao lado. Vale nas listas, nos documentos, nos recibos e nos rascunhos. Num rascunho da lista, `customer_name` e `customer_nif` a `null` são um consumidor final, ou um cliente por escolher (`customer_missing`). Nunca se escreve "Consumidor final" a quem deu o NIF.
- **Limite conhecido:** se duas pessoas, ou dois separadores, pedirem no mesmo instante o mesmo NIF novo, ficam duas fichas. O servidor aceita várias com o mesmo NIF, e o ecrã procura antes de criar, mas não vê a que ainda vai a caminho. Nas vezes seguintes aparecem as duas.
- **O nome pode juntar-se depois**, também quando já há faturas, porque a ficha tem NIF (Despacho, 3.3.4). As que já saíram ficam como estavam.

### Validar um rascunho

`checkDraft` devolve três listas:

| Lista | O que tem |
|---|---|
| `problems` | Tudo o que impede a emissão |
| `warnings` | O que é permitido, mas pode ser engano. Não impede nada |
| `to_confirm` | Os avisos que alguém tem de confirmar. Vão em `confirmed`, ao emitir. Também estão em `warnings`, com o campo e o texto. Se só se descobrirem ao emitir ou ao anular, a recusa é `needs_confirmation`, e o texto vem em `errors` |

**O que se confirma ao emitir.** Cada código vai uma só vez em `to_confirm`, mesmo que haja várias linhas com ele em `warnings`.

| Aviso | O que a pessoa confirma |
|---|---|
| `future_date` | A data. Depois deste documento, a série não aceita outro com uma data anterior |
| `clock_behind` | A hora do servidor |
| `unusual_vat_rate`, em cada linha | A região, o tipo de IVA e a taxa |
| `from_a_copy` | Que o documento não foi já emitido. O rascunho veio de uma [cópia reposta](servidor-http.md#repor-uma-cópia), que não sabe o que saiu depois dela |

**O que `unusual_vat_rate` propõe.** A taxa escrita pode ser a certa. Quem puser 13% numa refeição e deixar o tipo `NOR` engana-se no tipo, e não na taxa. Por isso, o servidor procura primeiro essa taxa em todas as regiões e tipos. O aviso vem no campo que pode estar errado, e `value` traz o que lá ficaria. Se houver mais do que uma hipótese, vêm todas, separadas por vírgulas, e o ecrã oferece-as sem escolher nenhuma. Deixa sempre confirmar como está.

| `field` | Quando | `value` |
|---|---|---|
| `vat_category` | A taxa é a de outro tipo de IVA na mesma região | O outro tipo, como `INT` |
| `tax_region` | A taxa é a do mesmo tipo noutra região | A região, como `PT`, ou `PT-AC, PT-MA` |
| `null`: é a linha toda | A taxa só existe mudando a região e o tipo, ou há hipóteses das duas maneiras | A região e o tipo, como `PT-AC INT`, ou `PT-AC RED, PT-MA RED` |
| `vat_percent` | Não a conhecemos em nenhuma região nem tipo | A taxa que conhecemos para aquela região e aquele tipo |

**O que já se recebeu vai no rascunho**, em `payments`, `withholdings` e `waives_withholding`, com as regras em [base-de-dados.md](base-de-dados.md#rascunhos). Só uma fatura-recibo se emite com eles.

- **"Como recebeu?" é a última pergunta**, sem nada marcado. É obrigatória antes de rever, se a empresa tiver aberta uma série de faturas-recibo. O valor e o dia já vêm escritos: com `amount` a `null`, um só pagamento é tudo o que falta, e `to_receive`, em `checkDraft`, diz quanto é.

  | Resposta | O que o ecrã faz |
  |---|---|
  | Ainda não recebi | Põe a série de faturas e tira os pagamentos do rascunho nesse momento, com "Desfazer". Não espera por emitir |
  | Dinheiro (`NU`), Cartão de débito (`CD`), Cartão de crédito (`CC`), MB WAY (`OU`), Transferência (`TB`) | Põe a série de faturas-recibo e um pagamento |
  | Outra | O mesmo, com a lista toda |
  | Só uma parte | Põe a série de faturas e tira os pagamentos do rascunho. Ficam só na memória da página, para o recibo |

- **MB WAY é `OU`**, e o papel diz "por outro meio". A Portaria n.º 302/2016 não tem código para ele, e `MB` é só para referências Multibanco. É leitura nossa.
- **O rascunho não guarda "Ainda não recebi".** Sem pagamentos, não se sabe se já responderam, e quem recarregar a página volta a responder.
- **"Só uma parte" emite uma fatura sem pagamentos e abre logo o recibo, já preenchido com eles.** A pessoa revê uma fatura normal, e é essa que sai. Enquanto o recibo não sair, o ecrã diz: "Falta o recibo dos 50,00 € que recebeu." **Quem fechar a página nessa altura perde os pagamentos**, porque os ecrãs não guardam nada no browser. A fatura continua na lista do que falta receber.
- **Uma fatura com pagamentos no rascunho não se emite** (`only_in_invoice_receipts`). É sempre um problema verdadeiro, e o ecrã mostra-o.
- **O dia da venda e o do pagamento têm de ser o mesmo** (`sold_before` e `paid_before_sale`, no pagamento). Os textos já dizem o que fazer, também a quem recebeu um adiantamento.
- **Emitir pode pedir quatro confirmações**, em `to_confirm`: `paid_earlier`, `may_pay_invoice`, `repeated_payment` e `large_sale_in_cash`, que é a [mesma dos recibos](#recibos). O texto da segunda e da terceira já diz qual é o outro documento. Em `may_pay_invoice`, o ecrã oferece primeiro registar o pagamento desse, e só depois continuar.
- **O documento emitido diz como se pagou**, nos mesmos três campos. `outstanding` é zero. Se `to_return` não for, o ecrã diz: "Há 61,50 € a devolver, se ainda não os devolveu." O programa não sabe se já se devolveram.
- **Depois de anular uma**, o ecrã diz: "Se ficou com os 123,00 €, falta passar o documento certo."
- **Quem grava um rascunho devolve o que leu nestes três campos**, mesmo que o ecrã não os mostre. Senão, apagava-os.

**Uma linha a zero só avisa** (`free_line`, em `unit_price` ou em `discount_percent`). O ecrã mostra o aviso ao pé da linha, **uma só vez por artigo**, e deixa emitir. Quem dá sempre a mesma amostra deixava de o ler, e deixava também de ler os outros.

Se a pessoa recebeu antes de passar a fatura, conta a taxa do dia em que recebeu, e a que escreveu pode ser a certa. O texto do aviso di-lo. Com esse dia em `tax_point_date`, o aviso só aparece se a taxa também não for a dele.

**Numa nota, a taxa e o preço vêm da fatura**, e por isso não há estes dois avisos. A exceção é uma nota só de IVA (`vat`): a taxa nova é escrita por alguém, e compara-se com a da data da fatura. Aí o aviso só procura na região da fatura, porque uma nota não a muda. As razões e as fontes estão em [validar sem emitir](base-de-dados.md#validar-sem-emitir).

**O ecrã nunca faz contas com os valores.** A única exceção é a [diferença de preço](#anular-ou-corrigir) numa nota, que é o que a nota leva. Mostra os que o servidor manda:

- **`lines` diz o valor de cada linha**, pela ordem do rascunho e já arredondado. É o que vai estar no documento e no PDF, e `getDocument` diz o mesmo em `amounts`. Uma linha por acabar, ou com um valor impossível, não tem `net`, e as outras continuam a tê-lo. O ecrã deixa esse lugar vazio: zero seria outra coisa.
- **Numa nota, `net` é o que a linha tira ou acrescenta**, e não o preço novo. Um desconto de 2 € em cada uma de 3 unidades dá 6 €, custassem elas o que custassem.
- **Uma linha que só corrige o IVA não muda o preço.** Em vez de `net`, traz `corrected_vat`, o imposto que a linha corrige. O ecrã chama-lhe "Diferença de IVA": no PDF, a coluna é "Diferença". Vem ao cêntimo, por isso pode ser zero numa linha barata ([dúvida 7.17](duvidas-at.md)).
- **A soma das linhas pode não dar o total ao cêntimo.** Cada linha arredonda-se sozinha para se mostrar, e o total só depois de somar as linhas de cada taxa. Duas linhas de 0,335 € mostram 0,34 € cada, e o total sem IVA é 0,67 €. Quando isso acontece, `lines_add_up` vem `false`. O que uma nota acerta já fica explicado [na frase dela](#anular-ou-corrigir), e não conta aqui. O ecrã explica-o junto do "Total sem IVA", que é o que não bate certo com as linhas: "Calculado com os valores exatos. Pode diferir em cêntimos da soma das linhas, que estão arredondadas." Numa nota que só corrige o IVA, compara-se `corrected_vat` com o IVA, e a frase vai junto do IVA. Nada está errado, e o ecrã não acerta nenhuma linha.
- **Só `gross` vem ao cêntimo.** A base e o IVA, do documento e de cada taxa, vêm com as casas que a conta tiver, de duas a dez, como `105.015` ([dúvida 3.4](duvidas-at.md)). O ecrã mostra-os com duas, como o PDF: a partir de meio cêntimo, arredonda para cima. Fá-lo sobre o texto, e nunca com um `number`. É o único arredondamento que faz num valor, e nunca soma o que arredondou. Ao corrigir um preço, um com mais de seis casas, que ninguém escreveu, lê-se com quatro e "cerca de". A nota leva a diferença exata.
- **Os valores que se mostram também podem não somar entre si.** Com 0,335 € e IVA a 23%, veem-se 0,34 € e 0,08 €, e o total é 0,41 €. Aí `totals_add_up` vem `false`, e o ecrã explica-o junto do total, com a frase do PDF: "Os totais são calculados com os valores exatos. Podem diferir em cêntimos da soma dos valores que aqui se mostram, que estão arredondados." Se `lines_add_up` também vier `false`, basta esta.

### Anular ou corrigir

O programa não sabe o que aconteceu. **O ecrã pergunta-o primeiro**, com as palavras da coluna do meio, e leva a pessoa ao pedido certo.

| O que aconteceu | O que a pessoa vê | O que o ecrã usa |
|---|---|---|
| O NIF, o nome ou outro dado do cliente está errado, e os valores estão certos | "Os dados estão errados": anular esta fatura e fazer outra | `cancelDocument`, e depois uma fatura nova com a data verdadeira da entrega em `tax_point_date` ([ofício](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/instrucoes_administrativas/Documents/Oficio-circulado-25131-2026.pdf), 4) |
| A venda nunca existiu, ou a fatura saiu em duplicado | "Esta venda não existiu": anular | `cancelDocument` (ofício, 5 e 6). O ofício não fala de duplicados: a segunda fatura de uma venda não tem venda nenhuma, por isso lemo-la assim |
| O cliente devolveu tudo, ou o contrato acabou depois da venda | "Creditar tudo" | `saveNote`, com `everything` (ofício, 6 e 17) |
| O cliente devolveu uma parte | "Devolver unidades" | `saveNote`, com `returned` |
| Houve um desconto depois da venda, ou o preço saiu alto demais | "Baixar o preço" | `saveNote`, com `less` |
| O preço saiu baixo demais | "Subir o preço" | `saveNote`, com `more` (ofício, exemplo 7) |
| Faturaram-se unidades a mais, que nunca foram entregues | "Faturei unidades a mais" | `saveNote`, com `returned`, por agora ([dúvida 7.18](duvidas-at.md)). A pessoa escreve no motivo que foram faturadas a mais |
| Ficaram unidades por faturar | "Faltaram unidades": fazer outra fatura | `saveDraft` ([dúvida 7.6](duvidas-at.md)) |
| A taxa de IVA está errada, e o preço certo | "Corrigir o IVA" | `saveNote`, com `vat` (ofício, 23 e 25) |
| Era para anular por causa dos dados do cliente, mas ele ficou com o original | Que o recupere ou, se não der, "Creditar tudo e faturar de novo" | `issueReplacement`, que emite as duas de uma vez. Só se não tiver recibos. A AT aceita-o por agora (ofício, 65 e 66). Vê [Uma fatura no lugar de outra](#uma-fatura-no-lugar-de-outra). O ecrã pede primeiro o original de volta, e só depois propõe este caminho |
| Era para anular por outra razão, e o original ficou com o cliente | Que o recupere ou, se não der, que fale com o contabilista | Nada. `issueReplacement` só muda o cliente |

**Uma nota verdadeira também não se anula.** Só se anula o que foi "invalidamente emitido" ([pergunta frequente 2764](https://info.portaldasfinancas.gov.pt/pt/apoio_contribuinte/questoes_frequentes/Pages/faqs-00082.aspx) da AT), e a nota de uma devolução que aconteceu não o foi. O ecrã nunca propõe anular notas para arrumar contas.

**O que o ecrã avisa, e quando.** O programa não sabe se a declaração do IVA já seguiu nem se o cliente recebeu a nota, por isso não recusa nada disto. Não é aconselhamento, e o ecrã diz para confirmar com o contabilista.

| Quando | O que avisa | Fonte |
|---|---|---|
| Antes de emitir uma nota de crédito com IVA | Guarde uma destas provas: a resposta do cliente a confirmar que recebeu a nota, o duplicado assinado por ele, ou o comprovativo de que lhe devolveu o dinheiro, com o número da nota. Sem uma delas, perde o IVA da nota, e o ecrã diz quanto é, se chegar a um cêntimo. Numa fatura em IVA de caixa não diz quanto: o imposto só é devido quando o cliente paga, ou no 12.º mês depois da fatura, e o programa ainda não sabe desse dinheiro. A quem compra como particular, a primeira não se sugere: ao balcão, ninguém responde. É a ficha que o diz (`is_taxable_person`), e não a fatura nem o rascunho da nota. Se só houver o registo da caixa de que se devolveu dinheiro vivo, não sabemos se chega, e o ecrã não o sugere | [Código do IVA](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva78.aspx), artigo 78.º, n.º 5; ofício, 11 a 16, 18 e exemplos 2 e 4; [Decreto-Lei n.º 71/2013](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto_Lei_71_2013.pdf), anexo, artigo 2.º, n.ºs 1 e 3 |
| Numa devolução ou num desconto | O IVA recupera-se até ao fim do período de imposto seguinte àquele em que aconteceu | Artigo 78.º, n.º 2 |
| Numa devolução de bens | O documento da devolução sai até ao 5.º dia útil seguinte. Não sabemos se isso abrange as notas de crédito ([dúvida 7.19](duvidas-at.md)) | [Artigo 36.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva36.aspx), n.º 3 |
| Se a fatura saiu com valor a mais, por engano | Corrigir é facultativo, e o IVA recupera-se em dois anos | Artigo 78.º, n.º 3; ofício, 21 |
| Se saiu com valor a menos, por engano | Corrigir é obrigatório. Não tem penalidade até ao fim do período seguinte ao da fatura | Artigo 78.º, n.º 3; ofício, 21 |
| Se a taxa estava errada e se cobrou a mais | O IVA recupera-se em quatro anos | Ofício, 27 |
| Se a taxa estava errada e se cobrou a menos | O imposto que falta entrega-se com uma declaração de substituição do período da fatura | Ofício, exemplo 11 |
| Depois de anular uma venda que não existiu | Se a declaração do IVA desse período já seguiu, é preciso substituí-la. Num erro só de dados do cliente, não é | Ofício, 4 e 5 |
| Depois de anular um documento de um mês já comunicado à AT, como uma fatura de novembro anulada em dezembro | Exporte outra vez o ficheiro **do mês do documento**, e não o do mês em que o anulou, e entregue-o pela mesma via. Não é preciso eliminar o primeiro: a AT só recolhe o que mudou de estado. Enquanto `training` for `true`, este aviso não aparece, porque nada foi comunicado | Ofício, 7; [perguntas frequentes](https://info.portaldasfinancas.gov.pt/pt/faturas/Pages/faqs-00978.aspx) 4954 e 4955 |

### Uma fatura no lugar de outra

Serve quando a fatura tem o cliente errado e ele ficou com o original, por isso não se pode anular. `checkReplacement` mostra o que ia sair, e `issueReplacement` emite a nota de crédito e a fatura nova, por esta ordem. **Saem as duas ou nenhuma.**

**O regime é transitório.** A AT aceita-o até a Diretiva (UE) 2025/516 estar toda aplicada, sem dizer uma data ([ofício](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/instrucoes_administrativas/Documents/Oficio-circulado-25131-2026.pdf), 65). Se deixar de valer, este caminho fecha.

| O quê | De onde vem |
|---|---|
| Primeiro uma nota de crédito que anule a totalidade da fatura, e a seguir a fatura nova | Ofício, 65 |
| Também servem várias notas que, somadas, a anulam. A última leva tudo o que resta | Leitura nossa: o ofício só fala de uma |
| A fatura nova diz que fatura corrige e quando se entregou o que se vendeu. Não precisa de dizer as notas | Ofício, 66. A data da entrega é um elemento da fatura se não for a da emissão ([Código do IVA](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva36.aspx), artigo 36.º, n.º 5, alínea f)) |
| No SAF-T, a referência vai em `OrderReferences`. Na nota, vai em `References`, como em todas | Leitura nossa ([dúvida 7.16](duvidas-at.md)) |
| As duas levam a data de hoje, e saem ao mesmo tempo | Escolha nossa |
| Só muda o cliente. As linhas são as da fatura errada, sem o que foi devolvido, e nenhum pedido as pode enviar | Escolha nossa. A data e a descrição erradas ficam para depois, e o ecrã di-lo |
| Cada fatura só tem uma no lugar dela, que ainda conte | Escolha nossa |
| Uma fatura-recibo não se troca por outra num só passo (`invoice_receipt_stays`). Se o original voltou, anula-se e emite-se outra. Se não, é com o contabilista: a nova tem de dizer qual corrige (Ofício, 66), e o rascunho não tem esse campo | Escolha nossa: o programa ainda não sabe passar o que foi pago |
| Com recibos que ainda contam, dela ou das suas notas (`receipts_stay`), ou notas de débito (`debit_notes_of_other`), é recusado | Escolha nossa: o programa ainda não sabe passar uns nem outras para a fatura nova |

- **O ecrã escolhe os dois identificadores ao começar**, o da fatura nova (no endereço) e o da nota, e nunca os muda. Repetir o pedido dá os mesmos dois documentos. Se o cliente, uma das séries, o motivo ou `undone_notes` forem outros, já não é o mesmo pedido, e recebe `already_replaced`. Vão no endereço da página, pela mesma razão que o de [um recibo](#emitir-sem-dar-dois-documentos-ao-cliente).
- **O ecrã mostra os clientes que a verificação devolve, e nunca os da pesquisa.** `customer` é o da fatura nova, tal como sairia nela, e `wrong_customer` é o da nota, tal como está na fatura errada. A ficha pode mudar entre a pesquisa e a verificação. Se mudar depois da verificação, `issueReplacement` responde `replacement_changed` e nada sai: o ecrã verifica outra vez e mostra o que mudou. `customer` vem `null` enquanto ninguém escolheu o cliente, ou se a ficha não existir. `wrong_customer` vem `null` se não houver fatura para substituir.
- **Sem resposta**, vale o mesmo que ao emitir: o ecrã envia outra vez, com os mesmos identificadores. Uma recusa não prova nada. Quem o diz é `replaced_by`, na fatura errada.
- **Enquanto a fatura nova contar, nenhuma nota da errada se anula** (`has_replacement`), porque ela conta com o que todas levaram.
- **Quem já creditou tudo** envia essa nota, em `note.issued`, e só sai a fatura. Se a nota tiver uma data que ainda não chegou, espera-se por esse dia (`note_in_future`). O programa não sabe porque é que a creditaram, por isso pede para confirmar que a venda se mantém (`sale_stands`).
- **Depois de outras notas, o ecrã pergunta por cada uma.** O programa não sabe se uma nota de crédito anterior foi verdadeira ou se só serviu para desfazer a fatura: duas notas de 100 euros podem ser um desconto de 100 e o resto, ou a mesma venda de 200 desfeita em duas vezes. `earlier_notes` diz quais são, com o total com IVA, a data, o motivo e as unidades que diz terem voltado. Por cada uma, o ecrã pergunta, sem resposta já marcada:

  > **Nota NC A/3, de 100,00 €:** o cliente devolveu alguma coisa ou teve um desconto?
  > 28 de dezembro de 2026, "Cliente errado"
  > - Sim
  > - Não, só servia para corrigir a fatura

  - **"Sim":** a nota conta. A fatura nova leva as unidades que o cliente ainda tem, pelo preço que ficaram a custar. Se for menos do que a errada, `less_than_invoice` diz quanto, sem IVA, e alguém confirma. Uma linha que valia alguma coisa nunca sai a zero sem isso.
  - **"Não":** vai em `undone_notes`, e a venda volta ao que era antes dela. Se a nota diz que voltaram unidades, o ecrã pergunta à parte: "Esta nota diz que o cliente devolveu 3 unidades. Elas não voltaram mesmo?" (`units_not_returned`). A fatura nova volta a cobrá-las, por isso a primeira resposta não chega.
  - O que foi oferecido continua lá nos dois casos.
  - **O motivo pode ter dados de pessoas.** Só vem aqui, a quem pode emitir, e quem pode emitir já vê todas as notas da empresa. Não vai em recusas nem no registo do servidor.
- **Os cêntimos têm duas comparações**, porque respondem a perguntas diferentes:
  - **A fatura nova está certa?** Compara-se com o que resta nas linhas da errada: o valor de cada uma, menos o que as notas anteriores lhe tiraram, com o IVA que tem hoje. Mais de dois cêntimos em alguma taxa não é um arredondamento, e é recusado (`not_the_same_amount`). Ninguém o pode confirmar.
  - **A venda fica com os mesmos valores?** Compara-se com a nota de crédito, que também leva o que as anteriores arredondaram. É quase sempre um cêntimo na base. Se o IVA foi corrigido depois de uma nota que só desfez a fatura, a diferença não é de arredondamentos: `vat_corrected_since` diz de que taxa para que taxa e quanto é, uma vez por cada mudança, e é outra confirmação. `cents_differ` diz de quanto é a maior diferença, e alguém confirma. Não há limite, porque o desvio é das notas e não da fatura nova.
- **Não há avisos sobre as linhas** (`unusual_vat_rate`, `free_line`), como nas notas. Vêm da fatura errada, ninguém as pode mudar aqui, e já foram vistas quando essa saiu. Se a taxa estiver mesmo errada, corrige-se antes, com uma nota só do imposto.
- **Só quem pode emitir verifica.** Quem só lê recebe `not_allowed` também em `checkReplacement`.
- **Se o cliente certo tiver outro IVA**, como na autoliquidação, o erro não é só nos dados dele. O programa não o sabe, e o ecrã avisa antes de começar.

**O que o ecrã diz depois de as emitir:**

| O que diz | Fonte |
|---|---|
| Envie a nota de crédito ao cliente da fatura errada, com uma explicação, e a fatura nova ao certo | Escolha nossa |
| Guarde uma destas provas: a resposta do cliente da fatura errada a confirmar que recebeu a nota, o duplicado dela assinado, ou o comprovativo de que lhe devolveu o dinheiro, com o número da nota. Sem uma delas, o IVA não se recupera, e o ecrã diz quanto é, como antes de emitir uma nota. O texto para lhe enviar já pede a resposta | [Código do IVA](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva78.aspx), artigo 78.º, n.º 5; ofício, 12, 18 e exemplo 2 |
| Se ele já deduziu o IVA, tem de o corrigir | Artigo 78.º, n.º 4 |
| O IVA continua a ser do período da venda, e não do da fatura nova. Confirme com o contabilista como declarar as duas | Leitura nossa do ofício, 66 ("salvaguardando o momento da exigibilidade do imposto") e 4 ([dúvida 7.21](duvidas-at.md)). O ofício não diz se o atraso da fatura nova conta, quando a primeira saiu a tempo ([dúvida 7.20](duvidas-at.md)) |

### Notas de crédito e de débito

O ecrã parte de uma fatura e nunca copia valores. `getCorrectable` diz o que resta dela, a pessoa escolhe o que muda, e `saveNote` grava um rascunho. A partir daí é um rascunho como os outros: valida-se com `checkDraft` e emite-se com `issueDraft`.

`correction` tem uma só de três formas:

| Forma | Para quê | Série |
|---|---|---|
| `everything` | Tudo o que ainda resta da fatura | `NC` |
| `lines`, com `returned` | Unidades que o cliente devolveu | `NC` |
| `lines`, com `less` | Unidades que passam a custar menos | `NC` |
| `lines`, com `more` | Unidades que passam a custar mais | `ND` |
| `vat` | A taxa estava errada, e o preço fica igual | `NC` se a taxa desce, `ND` se sobe |

- **O ecrã pergunta o preço certo e envia a diferença.** É no preço certo que as pessoas pensam. Mas se outra pessoa corrigir a fatura entretanto, o mesmo preço certo já é outra diferença, e o servidor não sabia de qual a pessoa partiu. Por isso, o ecrã calcula-a a partir de `unit_price_now`, para todas as unidades que restam, e mostra-a antes de gravar. **Se a mesma nota também devolver unidades dessa linha, desconta-as:** em 4 unidades a 10 euros, devolver 1 e baixar 1 euro às outras é `less` em 3 unidades, e não em 4. Faz a conta com números inteiros ou com uma biblioteca de decimais, e nunca com um `number` com casas decimais.
- **`unit_price_now` só muda com as correções de preço.** Já conta com os descontos e com as notas de débito, e é uma média se uma nota mudou só algumas unidades. Se não acabar, como um terço, é cortado na décima casa.
- **`left_of_returned` é o que ficou por creditar das unidades que voltaram por menos do que custavam.** Em 4 unidades a 10 euros, se uma voltar por 4, as outras continuam a custar 10 e ficam aqui 6. Está incluído em `value_left`, e `everything` leva-o.
- **A série tem de ir no mesmo sentido.** O rascunho não guarda se o preço subia ou descia: só o diz a série. Uma troca saía ao contrário, por isso é recusada ao gravar, com `only_in_credit_notes` ou `only_in_debit_notes`.
- **`everything` não tira o que as notas de débito acrescentaram.** Uma nota não corrige outra ([dúvida 7.3](duvidas-at.md)), e o cliente continua a devê-las. `checkDraft` avisa com `debit_notes_stay` e os números delas.
- **`everything` deixa a fatura a zero**, mesmo depois de outras notas. Há uma exceção: numa fatura com cerca de mil linhas ou mais, cada uma com centenas de milhares de unidades, podem sobrar alguns cêntimos, porque a nota precisava de mais linhas do que as 2000 que um documento leva. Também acontece com 16 casas decimais nas unidades, porque o preço já não pode ter casas que cheguem: medimos até 0,02 € em 206 mil euros, 0,19 € em 4,7 milhões e 1,99 € em 55 milhões. Outra nota com `everything` leva o que sobrar.
- **Os totais das notas de crédito somam o da fatura** ([dúvida 7.1](duvidas-at.md)). Por isso, a base de uma nota pode mexer-se, quase sempre menos de um cêntimo, e `checkDraft` já mostra os totais acertados. O preço continua a ser o da fatura. Quando se vê a diferença, `settled` diz quantos cêntimos a nota tem a mais do que as suas linhas, na base, no IVA e no total, ou a menos, se vierem com o sinal menos. O ecrã di-lo como o PDF, por palavras e sem o sinal, e cala o que vier a zero: "Esta nota acerta os cêntimos para que as notas somem o total da fatura: 0,01 € a mais no total." Numa nota emitida por uma versão anterior, podem vir todos a zero, porque os cêntimos só passaram de uma taxa para outra. Então a frase acaba em "somem o total da fatura, entre taxas de IVA." Se `lines_add_up` ou `totals_add_up` também vierem `false`, junta-se outra: "As parcelas que aqui se mostram estão arredondadas ao cêntimo." A dos valores exatos não se escreve numa nota com `settled`, porque o total dela não sai só das suas linhas.
- **Dois avisos sobre os totais de uma nota de crédito**, com o valor em `value`. `base_moves`: a base fica a dois cêntimos ou mais do valor das suas linhas. `vat_does_not_fit`: a nota leva menos IVA do que faltava, porque não cabe no total que resta. Acontecem quando uma só nota leva o resto depois de muitas anuladas, ou de muitas notas só de IVA. O total está certo, e a nota pode sair. O ecrã mostra-os junto dos totais, e não pede confirmação.
- **Num documento emitido antes das dez casas, o PDF fica como era.** As notas têm outras palavras ("Esta nota acerta os cêntimos que as notas anteriores da mesma fatura arredondaram"), e não há frase sobre os valores exatos. O ecrã usa sempre as frases novas.
- **`invoice_after` diz com quanto fica a fatura depois da nota**, já com os cêntimos acertados. É o mesmo que se lê depois de a emitir:

  | Campo | O que tem |
  |---|---|
  | `total` | A fatura, menos as notas de crédito e mais as de débito. Não muda com o que se recebeu |
  | `outstanding` | O que falta receber da fatura |
  | `to_return` | O que há a devolver, quando o que já se liquidou passa do que a fatura vale. Soma as notas anteriores e inclui o que o cliente reteve (`withheld`). O programa não sabe se já foi devolvido, e o ecrã di-lo |
  | `withheld` | O imposto que o cliente reteve nesta fatura, nos recibos que contam ou na própria fatura-recibo, ou `null` se não reteve nada: nunca vem a zero. A nota não o muda |
  | `outstanding_in_debit_notes` | O que falta receber nas notas de débito dela, com esta. Cada uma recebe-se à parte, por isso não está em `outstanding` |

  Uma nota de crédito tira primeiro o que falta receber do IVA que as notas de débito acrescentaram, e só depois o da fatura. Por isso, `outstanding` pode não descer. O ecrã mostra os valores como vêm, sem os somar, e cala os que vierem a zero, menos `total`. As frases dele:

  | Quando | O que diz |
  |---|---|
  | Por pagar, ou paga em parte | "A fatura fica em 80,00 €. Falta receber 30,00 €." |
  | Há o que devolver | "A fatura fica em 80,00 €. Há 20,00 € a devolver, se ainda não os devolveu." |
  | Há o que devolver, e `withheld` tem valor, a seguir à anterior | "Nesta fatura, o cliente reteve 230,00 € de imposto, que não lhe chegaram. Antes de devolver, fale com o contabilista." |
  | Nem uma coisa nem outra | "A fatura fica em 80,00 €." |
  | Falta receber em notas de débito, a seguir a qualquer das outras | "Nas notas de débito faltam 12,00 €, que se recebem à parte." |

  De `outstanding` e `to_return`, um vem sempre a zero. **O imposto retido não se devolve sem falar com o contabilista.** Conta como pago, por isso está em `to_return`, mas quem vendeu nunca o recebeu. Como se acerta depende do que o cliente fez com ele, e o programa não o sabe. `withheld` diz quanto foi na fatura toda. Numa nota de uma parte, nada diz quanto do que se devolve é desse imposto.

  `invoice_after` vem `null` numa fatura e sempre que o valor pudesse não ser o certo: sem `totals`, e enquanto houver um problema nas linhas, na série ou no que se corrige. Se só faltar o motivo, a data ou a confirmação do preço sem IVA, já vem. Com `null` numa nota, o ecrã diz: "Corrija a nota para ver com quanto fica a fatura." Um recibo passado entretanto muda estes valores e não muda `fingerprint`: ao emitir, o que conta é o que se lê do documento.
- **Se uma linha pedir mais do que resta, `totals` vem `null`**, em qualquer nota. O problema diz qual é a linha (`too_much_quantity`, `price_too_high` ou `too_much_value`).
- **Um desconto que não chega a tirar um cêntimo é recusado** (`too_little`), e a nota não sai sem valor. Também acontece se as notas anteriores já levaram esse cêntimo. Uma linha que não tira mesmo nada, com o preço a zero, dá `changes_nothing`. Se voltarem unidades, a nota sai na mesma a 0,00 €.
- **Se a pessoa devolver o que falta, o ecrã sugere `everything`.** Também o sugere quando ela escolhe uma parte: se o resto também for para devolver, mais vale ir já tudo.
- **O rascunho guarda linhas, e não a escolha.** `getDraft` volta a dizê-la em `corrects.correction`, na forma em que `saveNote` a recebe. `everything` é o que é tudo agora. Se outra nota for emitida ou anulada entretanto, o rascunho antigo volta como `lines`, `checkDraft` diz o que já não cabe, e emitir responde `draft_changed`. Para levar tudo outra vez, a pessoa escolhe-o de novo.
- **Escolher à mão todas as linhas também volta como `everything`**, porque é a mesma nota.
- **`correction` a `null` num rascunho de nota** quer dizer que outro programa o escreveu de uma maneira que estes tipos não dizem. O ecrã mostra as linhas, e só deixa emitir ou apagar.
- **`vat` tem de ter pelo menos uma linha.** O rascunho não guardava que era só do IVA. O ecrã espera que a pessoa escolha a primeira antes de gravar.
- **A fatura e as notas dela conferem-se antes de gravar**, porque é daí que saem as linhas. Se uma foi alterada, a resposta é `company_stopped`, e o rascunho não se grava. Uma nota sobre outra nota é recusada com `not_an_invoice`.
- **O rascunho de uma fatura nunca passa a nota, nem o contrário.** `saveDraft` e `saveNote` recusam-no com `other_draft`.
- **O motivo tem até 50 caracteres e é preciso para emitir.** Não é o Código do IVA que o pede: o artigo 36.º, n.º 6, quer a referência à fatura e o que nela se altera. Quem o pede é a [Portaria n.º 302/2016](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Portaria_302_2016.pdf), anexo I, 4.1.4.19.10.2, para o SAF-T: diz que "deve ser preenchido", mas não o marca como obrigatório. Recusar uma nota sem motivo é escolha nossa, porque é ele que explica a correção a quem a recebe.

### Anular uma fatura ou uma nota

**Enquanto um documento está a ser enviado por email, não se anula** (`being_sent`): ainda não se sabe se o original saiu. Dura um minuto, no máximo.

`cancelDocument` é só para administradores. Leva o mesmo que anular um recibo: o motivo, se a pessoa viu que o original já tinha saído (`original_printed`), a confirmação de que ele não ficou com o cliente e os avisos confirmados.

| Recusa | O que a pessoa faz |
|---|---|
| `has_notes` | Se as notas também foram um engano, anula-as primeiro (Despacho n.º 8632/2014, 3.3.8). Se a venda existiu, corrige o resto com outra nota |
| `has_receipts` | Anula primeiro os recibos, se a fatura foi mesmo um engano ([dúvida 5.12](duvidas-at.md)). Numa devolução ou num desconto, faz antes uma nota de crédito |
| `has_later_notes` | Anula primeiro as notas mais recentes da mesma fatura que contam com esta, da última para a primeira ([dúvida 7.15](duvidas-at.md)) |
| `original_not_recovered`, em `original_recovered` | Recupera o original. Se não conseguir, não anula. Se o erro está nos dados do cliente de uma fatura, o ecrã há de propor ["Creditar tudo e faturar de novo"](#uma-fatura-no-lugar-de-outra). Nunca diz só para emitir outra: a venda ficava com duas faturas. Nos outros casos, fala com o contabilista antes de fazer outra coisa |
| `has_replacement` | A nota de crédito abriu lugar a uma fatura nova, que ainda conta. Só se anula depois dela ([ver porquê](#uma-fatura-no-lugar-de-outra)) |
| `original_was_printed`, em `original_printed` | Alguém descarregou o original depois de a página abrir. O ecrã lê outra vez o documento e pergunta onde ele está |
| `required`, `too_long` ou `invalid_characters`, em `reason` | Corrige o motivo, que tem até 50 caracteres |
| `needs_confirmation`, com `clock_behind` | Confirma que a hora do servidor está certa |

- **As notas e os recibos que faltam anular vêm um de cada vez**, pela ordem da tabela, porque cada um pode mudar o seguinte. **O motivo e o original vêm juntos**, para ninguém corrigir um e ser recusado pelo outro. O aviso do relógio só vem depois de não haver nada a corrigir.
- **Se o original nunca saiu, não se pergunta por ele:** `original_recovered` vai a `false`, e o servidor não o exige. Ninguém tem de dizer que voltou uma coisa que nunca saiu. O servidor compara com a fatura bloqueada, por isso ninguém tira o original entre a comparação e a anulação.
- **`original_printed` é o valor lido, ou `true` se a pessoa disser que o original saiu.** O servidor pode não o saber, se alguém repôs uma cópia feita antes disso. Aceita-se o que ela diz, desde que o original já não esteja com o cliente, e isso fica no registo. Só se recusa quando o servidor sabe que ele saiu e a pessoa não o viu.
- **Repetir dá a mesma anulação**, mesmo com outro motivo, e seja o que for que a pessoa tenha visto.
- **Se a resposta se perder, nenhuma recusa posterior prova que não ficou anulado.** O ecrã lê o documento e vê `cancellation`.

### Pessoas

`listPeople` traz duas listas: `items`, com quem está ou esteve na empresa, e `invitations`, com os convites que ninguém aceitou.

- **Quem saiu continua na lista**, com `has_left`, e o ecrã mostra-a à parte. O código de utilizador tem de ficar, porque nunca mais pode ser de outra pessoa. **A lei não diz o mesmo do nome**, e por quanto tempo se pode mostrar ainda está por decidir, sobretudo se a pessoa nunca emitiu nada ([dúvida 5.15](duvidas-at.md)).
- **`can_sign_in` diz quem consegue entrar.** É `false` para quem saiu, para quem espera por um código de quem gere a instalação e para quem vem de antes de haver nomes de entrada. O ecrã mostra-o, porque explica `last_administrator`: um administrador que não consegue entrar não conta.
- **`joined_at` e `invited_by` mostram quem é novo.** Quem suspeita que alguém usou a palavra-passe de um administrador procura aqui: essa pessoa pode ter convidado outra, que continua a entrar. O ecrã mostra o dia ao lado de cada nome. **É quando entrou para a empresa, e não a última vez que abriu o programa.** Sem `invited_by`, foi quem gere a instalação, ou não se sabe: quem saiu e voltou é convidado com um código novo e fica com o antigo.
- **A lista não traz o nome de entrada**, porque só a pessoa precisa dele. Mas não é um segredo para um administrador: `aboutCode` di-lo a quem tiver um código de recuperação, porque quem se esqueceu da palavra-passe também pode não saber o nome. Quem pede esse código para alguém consegue por isso vê-lo.
- **Um convite fora do prazo continua na lista**, com `ends_at` no passado, para se ver que a pessoa não entrou. Convidá-la outra vez dá um código novo ao mesmo convite.

**Que papel escolher**

| Papel | Para quem | Pode |
|---|---|---|
| `admin` | Quem manda na empresa | Tudo, incluindo anular e gerir as pessoas. **Pode retirar qualquer outra pessoa, também quem criou a empresa** |
| `member` | Quem passa faturas | Gravar, emitir e receber. **Vê toda a faturação da empresa**, e não só a sua |
| `reader` | O contabilista, ou quem só consulta | Ver toda a faturação, pedir os PDF e exportar o SAF-T |

**Convidar o contabilista é o caso mais comum, e o papel certo é `reader`.** O trabalho dele é ler e exportar. Com `member`, podia emitir um documento em nome da empresa, e isso não se desfaz. Com `admin`, podia também anular documentos e retirar pessoas. O ecrã de convidar pergunta primeiro "É o contabilista?", sem resposta marcada. Se for, ou se for alguém que só precisa de consultar, escolhe `reader` e explica porquê. Se não for, pergunta "Também pode anular faturas e gerir pessoas?": "Sim" é `admin`, e "Não" é `member`. Se um dia for preciso mais, muda-se o papel, e vale logo.

O ecrã diz as duas frases a negrito da tabela a quem está a escolher o papel, antes de enviar o convite.

**O código de utilizador** vai em cada documento que a pessoa emitir (`SourceID`) e não muda, nem quando se corrige o nome dela. O ecrã sugere um a partir do nome e diz isto antes de enviar. Quem volta à empresa também tem de ser convidado com um código que ninguém tenha usado. Se o usar com o nome e a palavra-passe com que entrava, volta como quem era: fica com o código antigo, e o novo não se gasta. Na lista, quem convidou vê a pessoa antiga outra vez na empresa, e o convite desaparece. Com outra palavra-passe, a resposta é `login_taken`, conta como uma tentativa de entrar e não gasta o convite, a não ser à quinta vez.

**Mostrar um código.** Só aparece na resposta a `invitePerson` e a `offerRecovery`, e só serve no endereço da empresa. O ecrã mostra sempre os dois juntos. Além disso:

1. mostra-o com o prazo (`ends_at`) e um botão para copiar, e diz: "Este código só aparece agora. Entregue-o só a esta pessoa: quem o tiver entra no lugar dela.";
2. só fecha quando alguém carregar em "Já o copiei". Se alguém fechar ou recarregar a página antes, o browser pergunta. Quem for para outro ecrã do programa perde o código, e pede outro na lista de pessoas. O ecrã não o guarda no browser nem o põe no endereço da página, nem numa ligação para enviar, nem numa mensagem de erro;
3. se se perder, volta a pedi-lo: para um convite, com o mesmo código de utilizador, o mesmo nome e o mesmo papel.

**Se o código foi parar à pessoa errada**, o ecrã diz o que fazer, ao lado do convite e da pessoa:

| Era | Ainda ninguém o usou | Já o usaram |
|---|---|---|
| Um convite | Retirar o convite. O código deixa logo de servir, mesmo que alguém o tenha pedido outra vez entretanto | A resposta é `invitation_used`. Retirar da empresa a pessoa que entrou |
| Uma recuperação | Pedir outro código para a mesma pessoa. O primeiro deixa de servir | Retirar a pessoa da empresa, porque alguém entra em nome dela |

**Numa recuperação, o programa não diz se o código já foi usado.** Na dúvida, trate-o como usado.

Se já o usaram, é preciso também falar com quem gere a instalação, que pode repor o acesso, e ver na lista de documentos o que saiu entretanto. Quando a pessoa certa voltar a ser convidada, precisa de outro código de utilizador.

**O texto para a pessoa convidada**, que o administrador copia e envia. Serve a quem nunca viu o programa:

> **{nome de quem convida}**, de **{empresa}**, deu-lhe acesso ao programa onde a empresa passa as faturas. Na dúvida, telefone-lhe antes de abrir, para um número que já conheça.
>
> 1. Abra {endereço da empresa} no computador ou no telemóvel. Não é preciso instalar nada.
> 2. Escreva o código: **{código}**
> 3. Invente um nome para entrar e uma palavra-passe com 15 caracteres ou mais. Quatro palavras ao acaso são uma boa escolha. Mais ninguém fica a saber a palavra-passe, nem quem lhe deu o acesso. **Se já trabalhou nesta empresa,** use o nome e a palavra-passe que tinha.
> 4. Guarde o endereço: é por ele que volta a entrar. Se trabalha com várias empresas, também pode entrar em {endereço do programa}/entrar, com o NIF de cada uma. Cada empresa é uma entrada à parte, com a sua própria palavra-passe.
>
> O código serve uma só vez, até {dia e hora}. Se já não funcionar, peça outro a quem lho deu. Não o mostre a mais ninguém.
>
> *Só para desenvolver, com dados inventados. Os documentos não são faturas.*

**O endereço da empresa é `/empresas/{id}/codigo`**. A mesma página deixa entrar quem já tem conta. Escreve-se a seguir ao do programa, porque um código só serve na empresa que o deu. O código nunca vai no endereço. Os comandos de quem instala mostram o mesmo endereço. Quem abrir só o do programa com um código na mão lê que tem de abrir o que veio com ele.

O nome de quem convida vem de `listPeople`, com o código de utilizador que está na sessão. A última frase só aparece enquanto `training`, em `getCompany`, for `true`.

Para um `reader`, junta-se: "Vai poder ver os documentos da empresa, descarregar os PDF e fazer o ficheiro SAF-T. Não consegue emitir nem mudar nada. Só tem de ter cuidado com uma coisa: o primeiro PDF que alguém descarrega de cada documento é o original, que é para o cliente. O programa avisa quando ele ainda não saiu. Nesse caso, fale primeiro com a empresa."

O aviso é preciso porque, se for o contabilista a ficar com o original, o cliente recebe uma 2.ª via. O ecrã mostra-o também a ele, antes de pedir o PDF, quando `original_printed` for `false`.

**O que acontece a quem tem a sessão aberta**

| O que o administrador fez | O pedido seguinte dessa pessoa |
|---|---|
| Mudou o papel | Já conta o papel novo. O que deixou de poder dá `not_allowed` |
| Retirou-a da empresa | `not_found` em tudo, enquanto a sessão durar. O ecrã diz-lhe que já não trabalha nesta empresa. Só `getSession` dá `signed_out`, e entrar outra vez dá `wrong_credentials`. Ainda pode mudar a palavra-passe da conta que tinha, que não lhe serve para mais nada |
| Deu-lhe um código para recuperar o acesso | Nada muda até ela o usar. Aí acabam todas as sessões |
| Pediu outra palavra-passe | `signed_out`. Entra com a antiga e só pode escolher outra |

Um pedido que já tinha começado pode acabar. Quem deixa de ser administrador, ou sai, leva consigo os convites que fez e que ninguém usou: o ecrã avisa antes, e lê a lista outra vez depois.

**Recuperar o acesso ou pedir outra palavra-passe?** `offerRecovery` é para quem se esqueceu. `requireNewPassword` é para quando chegou a altura de a mudar, e a pessoa tem de saber a antiga. Nenhum dos dois serve se outra pessoa puder conhecer a palavra-passe. Nesse caso, um administrador retira logo a pessoa da empresa e pede a [quem gere a instalação](base-de-dados.md#entrar) que lhe reponha o acesso. Com o código, ela escolhe outra palavra-passe, e só volta a entrar com um convite novo, usado com o mesmo nome e a palavra-passe nova. O ecrã pergunta o que aconteceu, e não qual dos pedidos fazer.

**Quem se esqueceu da palavra-passe não consegue entrar para pedir ajuda**, e pode ser a única pessoa que administra a empresa. Por isso, o ecrã de entrada diz sempre a quem a pedir: "Esqueceu-se da palavra-passe? Peça um código a um administrador da sua empresa. Se não houver outro, fale com quem gere este programa." É igual para toda a gente e não depende do nome que se escreveu, ou dizia quem existe. A seguir mostra [com quem falar](#com-quem-falar), se quem aloja o programa o tiver dito.

**O que cada recusa quer dizer**

| Código | Quando | De onde vem |
|---|---|---|
| `user_code_taken` | Alguém tem ou teve esse código de utilizador | Despacho n.º 8632/2014, 3.3.6. Recusá-lo mesmo a quem nunca emitiu nada é escolha nossa |
| `already_invited` | Há um convite dentro do prazo com esse código, para outro nome ou outro papel | Escolha nossa: o primeiro convidado ficava com um código que não funciona, sem ninguém saber |
| `invitation_used` | Quis-se retirar um convite que já foi aceite | Escolha nossa |
| `last_administrator` | Mais ninguém que consiga entrar é administrador. Vale também para dois que saiam ao mesmo tempo: só um consegue | Escolha nossa |
| `code_for_oneself` | Um administrador pediu um código para si próprio | Escolha nossa: quem apanhasse a sessão aberta ficava com a conta |
| `needs_invitation` | A pessoa vem de antes de haver nomes de entrada | Escolha nossa |

**Se um administrador se retirar a si próprio** e a resposta se perder, repetir dá `not_found`, porque já não está na empresa. Se deixou de ser administrador, dá `not_allowed`. Nos dois casos, o ecrã lê a sessão e mostra o que ela tiver. Retirar um convite que já não existe é um sucesso, mesmo que nunca tenha existido: o que se queria já é verdade. Mas outro administrador pode tê-lo retirado antes e ter convidado a mesma pessoa de novo, com um código que ainda serve. Por isso, depois de retirar um convite, o ecrã lê a lista outra vez. Se o código de utilizador ainda lá estiver, diz: "Esta pessoa tem outro convite."

**Retirar uma pessoa leva a revisão que se leu**, tal como mudá-la. Se a resposta se perder, repetir com a mesma revisão é um sucesso enquanto ela estiver fora. Se entretanto voltou à empresa, a revisão é outra: a resposta é `changed_meanwhile`, e ninguém a retira sem querer. O mesmo acontece se outro administrador lhe mudou o papel ou o nome. Nesse caso, o ecrã mostra a pessoa como está agora e pergunta outra vez.

### Com quem falar

Vários textos mandam falar com quem gere o programa. `getInstallation` diz quem é: um nome, um email e um telefone, ou só alguns deles. É o único sítio de onde os ecrãs o leem. Quem aloja [escreve-o na configuração](servidor-http.md#com-quem-falar), e `contact` é `null` se não o fez.

- **Pede-se ao abrir a página, e guarda-se.** Quando fizer falta, pode já não haver rede. Se falhar, os textos ficam como estão, e não se mostra nenhum erro.
- **Não precisa de sessão nem de base de dados**, nem espera por lugar. Responde mesmo quando uma empresa não abre ou quando mais ninguém consegue entrar.
- **Se não houver contacto** (`null`), aparece no lugar dele: "Se não sabe quem é, pergunte a quem lhe deu acesso." Nunca se diz enquanto não houver resposta, nem se ela falhar: aí ninguém sabe se há.
- **Mostra-se uma só vez por página**, mesmo que dois textos mandem falar com essa pessoa. O `detail` das recusas não muda.

  | Onde | Quando |
  |---|---|
  | No ecrã de entrada, por baixo de "Esqueceu-se da palavra-passe?" | Sempre |
  | Falta uma série, de faturas, de notas ou de recibos | Só a quem não é administrador, e ao lado de "Peça a um administrador". Um administrador [cria-a ali mesmo](#criar-uma-série) |
  | `code_for_oneself`, `company_unavailable`, `company_stopped`, `key_reused`, `key_not_proved`, `second_copy_stopped`, `series_before_certificate`, `newer_document` e `not_the_same_amount` | Logo, porque só repetir não resolve |
  | `internal_error`, `signing_unavailable` e `month_takes_too_long` | Só quando volta a acontecer. Da primeira vez, basta tentar outra vez |

- **O ecrã é que faz as ligações**, e só duas: `mailto:` seguido do email, com `%2B` em vez de cada `+`, que alguns programas leem como um espaço ([RFC 6068](https://www.rfc-editor.org/rfc/rfc6068.html#section-5)), e `tel:` seguido do telefone sem os espaços. O servidor só aceita caracteres que não mudam nada nelas. O nome é texto, e nunca HTML nem uma ligação.
- **É o mesmo para todas as empresas da instalação.** O ecrã não o mostra como se fosse da empresa onde a pessoa trabalha.

### Criar uma série

Sem uma série não se emite nada. Uma empresa nova não tem nenhuma, e uma que se repôs de uma cópia tem-nas todas fechadas. Um administrador cria-a no ecrã, com `createSeries`, e as outras pessoas não podem. **Hoje são sempre séries de formação.**

`listSeries` traz em `to_create` o que o ecrã precisa, e `null` a quem não as pode criar.

**Quem tem uma empresa não sabe o que é uma série.** Onde ela falta, o tipo já se conhece, e o ecrã mostra um só botão, com o código de `to_create.codes`:

> **Criar a série das faturas: FORM2026**
> É o princípio do número, como em FT FORM2026/1. Serve também nos anos seguintes.

- **Mudar o código fica atrás de uma ligação.** Quem a abrir lê: "Uma série não se apaga, e o código não volta a servir." É a regra, também noutro programa ([Despacho n.º 8632/2014](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Despacho_n%C2%BA_8632_2014_03_07.pdf), 1.8 e 1.9).
- **O identificador escolhe-se ao abrir**, e se a resposta se perder repete-se o mesmo pedido. Dá a mesma série. Com outro tipo ou outro código, é `series_already_created`: a primeira ficou criada, e o ecrã lê a lista outra vez.
- **Os códigos propostos dizem que são de formação,** e deixam os curtos, como `2027`, para as séries verdadeiras.

**Depois de repor uma cópia,** a base não sabe que códigos se usaram a seguir a ela. Repetir um dava o mesmo número a dois documentos diferentes, e isso não se corrige. Por isso, o código proposto leva o mês, o dia, a hora, o minuto e o segundo da reposição, em UTC, como `FORM2027-R0105143055`. A base que se perdeu é de antes desse segundo, e nunca o usou. `asks_if_used` diz quando é preciso perguntar:

| `asks_if_used` | O ecrã |
|---|---|
| `never` | Não pergunta. A empresa nunca foi reposta |
| `if_changed` | Só pergunta a quem mudar o código proposto |
| `always` | Pergunta sempre. Ao repor, o relógio do servidor estava atrasado em relação à cópia, ou foi uma versão antiga que a repôs, e então nem o proposto é certo |

A pergunta é **"Já usou este código noutro programa, ou antes de repor uma cópia?"**, com esta explicação: "Se já o usou, dois documentos diferentes ficam com o mesmo número, e isso não se corrige." "Não" vai em `confirms_never_used` a `true`, e fica registado quem o disse e quando, também se o código acabar por ser um que o servidor sabe que é novo. Com `if_changed`, "Sim" ou "Não sei" volta ao código proposto. Com `always` também esse pode ter sido usado, e a ajuda diz: "Não sabemos se este código é novo. Responda «Não» só se tiver a certeza de que nunca o usou. Se não tiver, escolha outro." Sem a confirmação, o servidor recusa com `may_have_been_used`.

- **Um código que não se aceita** diz o que mudar, porque são três coisas diferentes:

  | Código | Frase |
  |---|---|
  | `series_code_characters` | "Só pode ter letras sem acentos e algarismos, com um ponto, um hífen ou um traço em baixo entre eles." |
  | `series_code_of_the_at` | "Não pode começar por AT, que é das Finanças. Escolha outro começo." |
  | `too_long` | "É demasiado longo. Encurte-o." Cabem 35 caracteres |

- **`series_code_taken`:** o código já serviu para esse tipo, numa série aberta ou fechada, ou num documento recuperado. Maiúsculas e minúsculas contam como iguais.
- **`series_already_open`:** já há uma série aberta para os mesmos documentos, e `value` tem o código dela: "Já há uma série aberta para estes documentos: FORM2026." O ecrã lê a lista outra vez e segue com essa. Acontece se dois administradores a criarem ao mesmo tempo, ou se a página for recarregada a meio. Uma de IVA de caixa ou para documentos recuperados não conta, porque leva outros. Quem quiser mais do que uma usa [o comando](servidor-http.md#experimentar).
- **`validation_code` vai sempre a `null`.** É o lugar do código que a AT dá quando se comunica uma série, e as de formação não têm um. Outra coisa é recusada, com `only_with_certificate`.
- **As de IVA de caixa e as de documentos recuperados** criam-se com [o comando](servidor-http.md#experimentar), e não aqui.

### Exportar o SAF-T

`exportSaft` faz o ficheiro de um ano ou de um mês. Podem pedi-lo o `admin` e o `reader`. O `member` não: passar faturas não precisa dele, e o ficheiro leva de uma vez os dados de todos os clientes. Quando `training`, em `getCompany`, for `false`, o ecrã diz isso ao lado do botão: *"Leva os dados de todos os seus clientes. Em vez de o enviar por email, convide o contabilista."* Antes disso não há clientes verdadeiros nem nada para o contabilista, e o aviso é [outro](#enquanto-o-programa-não-tem-certificado). A resposta não é JSON, é o próprio ficheiro, e `download`, em `web/src/call.ts`, devolve-o com o nome.

**O que o ecrã já faz.** Pergunta o período, mostra o aviso de teste e entrega o ficheiro. O prazo, a via por onde se comunica, o convite ao contabilista e o que fazer no Portal das Finanças ainda lá não estão: nada disso vale para um ficheiro de teste. **Têm de estar antes do primeiro ficheiro verdadeiro.**

**O que o ecrã pergunta**

| Caso | O que propõe | Porquê |
|---|---|---|
| Comunicar as faturas à AT | O mês anterior ao de hoje | Comunica-se um mês de cada vez, no início do seguinte ([Decreto-Lei n.º 198/2012](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto-Lei%20n%20_198_2012_24_08.pdf), artigo 3.º, n.º 2). É o que aparece escolhido ao abrir |
| O contabilista pediu, com `training` a `false` | O período que ele disser, e antes disso o convite | Com um convite de `reader`, exporta ele, e o ficheiro não anda por email |
| A AT pediu o ficheiro numa inspeção | O ano inteiro | É a regra. Só se divide em meses completos se o tamanho der problemas ([Portaria n.º 302/2016](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Portaria_302_2016.pdf), anexo I, 1, alíneas c) e i), e [pergunta frequente 2740](https://info.portaldasfinancas.gov.pt/pt/apoio_contribuinte/questoes_frequentes/Pages/faqs-00082.aspx)) |

**Até quando se comunica.** O ecrã não escreve o dia numa mensagem fixa, porque a lei o muda. Calcula-o com esta tabela:

| Documentos de | Até ao dia | Fonte |
|---|---|---|
| Até novembro de 2026 | 5 do mês seguinte | [Decreto-Lei n.º 198/2012](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto-Lei%20n%20_198_2012_24_08.pdf), artigo 3.º, n.º 2, na redação da Lei n.º 12/2022 |
| Dezembro de 2026, comunicados em janeiro de 2027 | 5, por precaução | A regra nova já está em vigor nesse dia, mas não encontrámos nada que diga se vale para documentos de antes. Não se sabe, por isso usa-se o prazo mais curto |
| Janeiro de 2027 em diante | 7 do mês seguinte | [Orçamento do Estado para 2027](https://app.parlamento.pt/webutils/docs/doc.pdf?path=c445e5b2-5910-4d64-9897-25d116509b2f&fich=63024757-51ad-4792-a3d2-dc85ccfa198b.docx&Inline=true), artigo 123.º, em vigor a 1 de janeiro de 2027. A 28 de dezembro de 2026 ainda não o encontrámos no Diário da República: confirma-o antes de o pores num ecrã |

O que se comunica em agosto pode seguir até ao último dia desse mês, sem penalidade ([pergunta frequente 4944](https://info.portaldasfinancas.gov.pt/pt/faturas/Pages/faqs-00978.aspx)). O ecrã mostra o prazo normal e diz isto ao lado.

**A via não se muda a meio do ano**, a partir de 1 de janeiro de 2027: o mesmo artigo 123.º não deixa "alterar a via da comunicação no decurso do ano civil". Quem comunicava por webservice, noutro programa, pode passar a entregar o ficheiro a meio do ano? **Não sabemos** ([dúvida 6.19](duvidas-at.md)). O ecrã pergunta quem enviava as faturas às Finanças nesse ano. Se era o outro programa, diz para o confirmar com o contabilista antes de entregar o ficheiro. Avisa, e não impede.

**O que fazer com o ficheiro.** Entrega-se no Portal das Finanças, no e-Fatura, como "ficheiro multidocumento" ([pergunta frequente 4937](https://info.portaldasfinancas.gov.pt/pt/faturas/Pages/faqs-00978.aspx)), e não por email à AT. Depois confere-se em Faturação, Emitente, Consultar Documentos (4954). Nada disto vale para um ficheiro de teste.

Não há outras datas, nem escolha de séries ou tipos de documento: a lei não deixa quem usa o programa escolher o que fica de fora (Despacho n.º 8632/2014, 2.6.4).

**Um mês ou um ano que ainda não acabou** exporta-se até ao dia de hoje. O ecrã diz antes: *"Este mês ainda não acabou. O ficheiro só leva os documentos até hoje. Para o comunicar, espere pelo fim do mês."*

#### Enquanto o programa não tem certificado

Com `training` a `true`, o ecrã mostra isto ao lado do botão, antes de qualquer pedido, e não numa janela que se feche sem ler:

> **Só para desenvolver, com dados inventados.** Não o entregue à AT nem ao contabilista. Os documentos não são faturas.

O nome também o diz, porque o ficheiro sai do ecrã e pode chegar a quem nunca viu o aviso: `TESTE-SAFT-599999993-2026-11.xml`. Leva o NIF da empresa, para quem tem várias não os confundir. Lá dentro, o cabeçalho tem a mesma frase, e os dados de quem produz o programa em vez dos da empresa. Não sabemos se o portal da AT recusa um ficheiro destes ([dúvida 6.15](duvidas-at.md)), por isso o programa não promete que alguém trave o engano.

#### Quando não há ficheiro

| Código | O que aconteceu |
|---|---|
| `nothing_to_export` | O período não tem documentos nem recibos. O texto lembra que uma empresa que não passou nenhuma fatura durante um mês tem de o dizer à AT no Portal das Finanças, no prazo da tabela de cima (Decreto-Lei n.º 198/2012, artigo 3.º, n.º 9). Diz "nem noutro programa", porque quem muda de programa a meio do mês tem faturas no outro. **Um mês só com recibos dá um ficheiro, e não este erro.** O ecrã tem de lembrar o mesmo nesse caso: não houve faturas, e lemos que os recibos fora do IVA de caixa não dispensam de o dizer. Falta um sinal na resposta, que vem com os ecrãs |
| `invalid_period` | O período não existe ou ainda não começou |
| `year_takes_too_long` | O ano não ficou feito a tempo, quase sempre por haver muitos documentos. **O texto diz para pedir um mês de cada vez, e para guardar os ficheiros todos sem os juntar.** Repetir o ano em princípio dá o mesmo. Quando é o tamanho que o pede, valem meses completos ([Portaria n.º 302/2016](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Portaria_302_2016.pdf), anexo I, 1, alínea i), e [pergunta frequente 2740](https://info.portaldasfinancas.gov.pt/pt/apoio_contribuinte/questoes_frequentes/Pages/faqs-00082.aspx)) |
| `month_takes_too_long` | Nem um só mês ficou feito a tempo. Não há nada mais pequeno para pedir, porque cada ficheiro começa por conferir todos os documentos da empresa. O texto manda tentar mais tarde e, se voltar a acontecer, avisar quem gere o programa. Leva `support_id`, como `internal_error`, para essa pessoa encontrar o pedido nos registos |
| `company_stopped` | Um documento foi alterado depois de emitido |
| `no_producer` | Esta versão não diz quem a produz, e o cabeçalho ficava em branco |

**Este pedido pode levar quase um minuto, e o ecrã explica porquê.** Antes de escrever o ficheiro, o servidor confere se alguma coisa foi alterada desde o primeiro documento que a empresa emitiu, mesmo quando se pede um só mês. O ecrã diz isso, e pede para não se fechar a página: o ficheiro é só para quem está à espera dele.

**Pedir outra vez é sempre seguro**, também depois de uma resposta perdida. O ficheiro novo tem o que existir nesse momento: a data em que foi feito, um fim mais tarde se o período ainda corre, e os documentos que entretanto se anularam. Entregar à AT mais do que um ficheiro do mesmo período não repete documentos: ela só junta os que faltam e os que mudaram de estado. É assim que segue uma anulação feita depois da entrega ([pergunta frequente 4954](https://info.portaldasfinancas.gov.pt/pt/faturas/Pages/faqs-00978.aspx)).

**O ficheiro grava-se tal como veio.** Está em Windows-1252, e abri-lo como texto estragava os acentos. O ecrã usa o `Blob` sem lhe tocar.

### Dados da empresa

**O email da empresa é para onde os clientes respondem**, quando recebem um documento por email. O ecrã di-lo ao pé do campo: "É para este email que os clientes respondem." Por baixo, mostra a todos quem o mudou e quando (`email_changed`), também depois de alguém o tirar: quem o mudasse ficava com as respostas, e no registo ninguém dava por isso. Com `email_is_from_a_copy`, o endereço veio de uma cópia de segurança e pode já ter sido trocado. O ecrã pergunta a um administrador: "Este email vem de uma cópia de segurança. Ainda está certo?" Se sim, grava o mesmo. Até lá, nada se envia. Só um administrador o muda, com `changeCompanyEmail`, à parte do resto: assim, um ecrã que não o mostre nunca o apaga. Leva a mesma `revision` da empresa. Sem ele, nada se envia. Não aparece em nenhum documento.

`changeCompany` muda o nome, a morada e o fuso horário. O nome, a morada e a localidade vão cada um numa linha do papel, por isso não podem ter mudanças de linha nem caracteres que ninguém vê (`invalid_characters`). **O NIF nunca muda**: outro NIF é outra empresa. O regime de IVA também não se muda aqui, porque é de cada série.

- **Os documentos já emitidos ficam como estão.** Cada um tem a sua cópia dos dados de quem o emitiu.
- **Um rascunho aberto fica igual, e o que a pessoa reviu continua a valer.** Os documentos de treino levam os dados de quem produz o programa, e não os da empresa, por isso mudar a empresa não dá `draft_changed`. Depois de gravar, o ecrã diz: "Os documentos já emitidos não mudam. Os rascunhos também ficam como estão." Quem tem um rascunho aberto não vê nenhum aviso.
- **Em formação, os dados novos não aparecem em nenhum documento**, nem nos próximos. O ecrã diz isso ao gravar, para ninguém os procurar no PDF e pensar que falhou.
- **Quando houver documentos a sério, isto muda.** Os dados da empresa passam a ir em cada um. Têm então de entrar na impressão digital do rascunho, para ninguém emitir com uma morada que não viu.
- **Só o fuso horário já conta.** Os Açores têm uma hora a menos. Perto da meia-noite, o dia pode passar a ser outro: um rascunho sem data dá `draft_changed`, e uma série com um documento do dia seguinte só volta a emitir com esse dia ou um posterior. **A qualquer hora, a hora escrita nos documentos anda para trás na mesma série:** depois de um das 10:15 em Lisboa, pode sair um das 9:20 nos Açores. O programa não avisa nem pede confirmação, porque compara as horas em UTC e a ordem está certa. É escolha nossa ([dúvida 4.1](duvidas-at.md)). O ecrã pede uma confirmação antes de mudar o fuso, e diz isto.
- **Mudar o fuso não muda o IVA do que já está escrito.** A região está em cada linha, em `tax_region`. O que muda é a [proposta](#escrever-uma-linha) para um cliente que ainda não comprou o artigo, que passa a ter a região nova. Quem já comprou continua com a da última venda. O ecrã di-lo ao lado do fuso.

**O que a lei quer ver nos papéis de certas empresas** muda-se à parte, com `changeParticulars`, só por um administrador. Lê-se em `particulars`, no `getCompany`. Um ecrã que não mostre estes campos nunca os apaga.

| Campo | De quem |
|---|---|
| `kind` | De todas. É o único que não pode ficar por responder |
| `registry`, a conservatória | De todas, e só facultativa para quem trabalha em nome individual e para as outras entidades. O número lá é o NIF |
| `capital` e `paid_in` | Das sociedades por quotas, das anónimas, das comanditas por ações e, se quiserem, das cooperativas. `paid_in` a `null` quer dizer que está todo pago |
| `equity` | Das três primeiras: se o capital próprio do último balanço passa de metade do social (`above_half`) ou, se não passa, quanto é (`half_or_less`). `null` se ninguém souber |
| `in_liquidation` | De todas, menos de quem trabalha em nome individual e das outras entidades |
| `origin` | Só das sucursais: o tipo, a sede, a conservatória e o número da sociedade no país dela. Vai tudo ou nada. A morada da sucursal é a da empresa |
| `registrations` | De qualquer uma, até 50. `null` é por responder, e a lista vazia diz que não há nenhum |

- **As sociedades** indicam isto em toda a atividade externa, e também as sucursais, que juntam a isso onde a sociedade está matriculada no país dela ([Código das Sociedades Comerciais](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto-Lei_76-A-2006.pdf), artigo 171.º). Os tipos de sociedade são os do artigo 1.º, n.º 2.
- **Quem estiver no registo comercial indica a conservatória no SAF-T,** seja de que tipo for ([Portaria n.º 302/2016](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Portaria_302_2016.pdf), anexo I, 1.2). Por isso, ninguém fica impedido de a escrever. Esse campo não aceita `^`, e o servidor recusa-o logo aqui.
- **`registrations` depende do ofício, e não do tipo de empresa.** Quem faz obras tem um alvará ou um certificado ([Lei n.º 41/2015](https://files.diariodarepublica.pt/1s/2015/06/10700/0351403549.pdf), artigo 17.º, n.º 3), quem vende casas de outros tem uma licença ([Lei n.º 15/2013](https://files.diariodarepublica.pt/1s/2013/02/02800/0076000769.pdf), artigo 13.º), e há também as agências de viagens ([Decreto-Lei n.º 17/2018](https://files.diariodarepublica.pt/1s/2018/03/04800/0121501234.pdf), artigo 5.º), a segurança privada (Lei n.º 34/2013, artigo 37.º, na redação da [Lei n.º 46/2019](https://files.diariodarepublica.pt/1s/2019/07/12800/0337703415.pdf)), o alojamento local, que também mostra o nome do estabelecimento ([Decreto-Lei n.º 128/2014](https://files.diariodarepublica.pt/1s/2014/08/16600/0457004577.pdf), artigo 17.º), os transitários ([Decreto-Lei n.º 255/99](https://files.diariodarepublica.pt/1s/1999/07/156a00/42074210.pdf), artigo 12.º) e a animação turística (Decreto-Lei n.º 108/2009, artigo 8.º, na redação do [Decreto-Lei n.º 186/2015](https://files.diariodarepublica.pt/1s/2015/09/17200/0694706982.pdf)). Se faltar algum, `other` leva o nome.
- **Um `producer` tem um número por cada tipo de resíduo,** e tem de o pôr nas faturas ([Decreto-Lei n.º 152-D/2017](https://faolex.fao.org/docs/pdf/por215351.pdf), artigo 19.º, n.º 6, e [perguntas da APA](https://apambiente.pt/sites/default/files/_Residuos/FluxosEspecificosResiduos/FAQ_visible_fee_numero_registo_produtores.pdf)). A lista junta os tipos desse diploma (artigo 2.º, n.º 1) aos dos plásticos de utilização única, como os [toalhetes e os balões](https://apambiente.pt/sites/default/files/_Residuos/FluxosEspecificosResiduos/ERE/Plasticos_utilizacao_unica/faq_toalhetes_baloes.pdf). Um tipo novo acrescenta-se ao programa e ao contrato, sem mudar a base de dados.
- **Em `self_care` ainda não há onde pedir o número:** a APA não abriu esse registo ([perguntas da APA](https://apambiente.pt/sites/default/files/_Residuos/FluxosEspecificosResiduos/Autocuidados/faq_autocuidados.pdf), C1). O ecrã aceita-o de quem já o tenha, mas não o exige nem diz que falta.
- **O capital próprio volta a perguntar-se todos os anos.** Quase todas as sociedades apresentam as contas nos três meses a seguir ao fim do ano (artigo 65.º, n.º 5), por isso a partir de 1 de abril `equity_due` vem `true`, e até lá vale a resposta que havia. Quem responder o mesmo manda `confirms_equity`. Sem isso, mudar outro campo não rejuvenesce a resposta.
- **Mudar o capital pede outra vez o capital próprio,** porque a pergunta é sobre metade dele. Se a resposta for a mesma e faltar `confirms_equity`, o servidor recusa com `capital_changed`, em `/particulars/equity`. O ecrã pergunta logo que a pessoa muda o capital, e lembra que ela também pode responder que ainda não sabe (`null`). Pergunta também outra vez se está todo pago: o servidor não o recusa, e `paid_in` a `null` dizia-o de um capital sobre o qual ninguém respondeu.
- **Nenhum destes textos pode ter mais de uma linha,** nem caracteres que ninguém vê: são para ir no meio de uma linha do papel.
- **A sede é a morada da empresa,** a de `changeCompany`. Quem tem a loja noutro sítio escreve lá a sede.
- **Um campo que não é daquele tipo de empresa** é `not_of_this_kind`. O ecrã limpa-o quando a pessoa muda o tipo.
- **Quem cria a empresa já diz o tipo,** no [`create-company`](servidor-http.md#os-comandos-de-quem-instala). Só vem a `null` nas que se criaram antes de haver esta pergunta.
- **`lines` traz estes dados já escritos,** com as palavras que vão ter nos documentos quando eles forem da empresa. `company` é a linha por baixo do NIF, e `registrations` são as do fim. O ecrã mostra-as como vêm, para a pessoa ver o que vai sair, e nunca escreve as suas. Falta nelas o que ninguém respondeu.
- **Nos documentos de formação, estas linhas não aparecem.** O cabeçalho deles é de quem produz o programa ([Despacho n.º 8632/2014](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Despacho_n%C2%BA_8632_2014_03_07.pdf), 1.5), e o capital de outra empresa não era o dele. O ecrã diz as duas coisas ao lado: "As faturas da sua empresa vão levar estas linhas. Os documentos de formação não as têm, porque não são faturas."
- **Um registo gravado por uma versão mais nova do programa** vem em `unknown`, com o que está na base de dados. A empresa abre na mesma. O ecrã mostra o número, como "Registo que esta versão não conhece", sem deixar mudá-lo nem retirá-lo, e envia-o como veio. Se faltar ou vier diferente, o servidor recusa com `unknown_registration` e não grava nada. O resto da ficha pode mudar.

O ecrã destes campos tem de dizer, ao lado de cada um:

- **Na conservatória e no capital:** que a resposta está na certidão permanente da empresa.
- **Em quanto do capital já está pago:** que quem não sabe deixa o capital em branco e pergunta ao contabilista. `paid_in` não tem como dizer que ninguém sabe, porque o papel também não podia: um capital sozinho lê-se como todo pago. Com o capital em branco, o ecrã não pergunta quanto está pago nem pelo capital próprio, e diz antes que essa resposta também não se grava.
- **No capital próprio:** que só vai aparecer nas faturas se for metade do capital social ou menos, e que é a lei que o manda. Tem três respostas: mais de metade, metade ou menos, com o valor, e uma para quem ainda não sabe, ou ainda não tem balanço, como uma empresa nova. Esta última manda `null`.
- **Nos registos:** uma resposta para quem não tem nenhum, que manda a lista vazia. Sem ela, fica por responder. Retirar o único que havia não é essa resposta: manda `null`, e o ecrã volta a perguntar.
- **No alojamento local:** que o nome é o que está no registo do estabelecimento. Quem tem vários junta um registo por cada um.
- **Nos produtores:** que também o é quem embala o que vende, e quem traz de fora do país o que é o primeiro a vender cá, mesmo sem fabricar nada. Há muita gente que não o sabe.
- **A quem deixou campos por preencher:** que a lei quer esses dados nas faturas de uma sociedade, e que a falta deles não impede ninguém de emitir. O aviso aparece se `kind` ou `registry` forem `null`, onde há `equity` também se `capital` o for, e numa sucursal também se `origin` o for. `equity` a `null` não o faz aparecer: é também a resposta de quem ainda não tem balanço. Nesse caso, a linha diz "Ainda sem balanço, ou por saber". Em nome individual, e nas outras entidades, a conservatória em branco não o faz aparecer.
- **A quem diz que trabalha em nome individual, com um nome que acaba em "Lda." ou "S.A.":** que confirme os dois antes de gravar. O servidor aceita-os.

**Mudar aqui não avisa as Finanças.** Depois de gravar um nome ou uma morada, o ecrã diz: "Esta mudança só fica no programa. Pode ter de a comunicar também às Finanças, e há prazos. Confirme com o seu contabilista." O ecrã não diz se é preciso, porque depende da empresa:

- Quando muda alguma coisa do que se declarou no início da atividade, é preciso entregar uma declaração de alterações, em regra em 15 dias. Há dispensa para o que está sujeito a registo na conservatória do registo comercial, e para as entidades inscritas no ficheiro central de pessoas coletivas que não estejam sujeitas a esse registo ([Código do IVA](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva32.aspx), artigo 32.º, n.ºs 1 a 3).
- Mudar o domicílio fiscal também se comunica, e só produz efeitos depois disso ([Lei Geral Tributária](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/lgt/Pages/lgt19.aspx), artigo 19.º, n.ºs 3 e 4). O programa não sabe se a morada da empresa é o domicílio fiscal.

As duas ligações foram abertas a 28 de dezembro de 2026.

### Rever as taxas de IVA, uma vez por ano

Em janeiro, o Orçamento do Estado pode passar produtos de uma taxa para outra. A ficha de cada artigo guarda a categoria que tinha, e continua a propô-la. Se a ficha não a disser, propõe-se a da última venda, que também pode ser a antiga. **O programa conhece as taxas que existem, e não sabe que taxa tem cada produto.** Por isso, uma vez por ano, pede a alguém que veja.

`getCompany` traz o ano por rever em `rates_to_review`, como `2027`. Vem a `null` quando não há nada a mostrar:

| Quem pergunta, e quando | `rates_to_review` |
|---|---|
| Quem só emite (`member`) | Sempre `null`: não corrige fichas, e não é a ele que se pede |
| Uma empresa sem nenhum artigo de antes deste ano com a taxa reduzida, a intermédia ou a normal, na ficha ou, se ela não a disser, na última venda | `null`: quem só vende sem IVA não tem nada para rever |
| Uma empresa que passou a vender ao abrigo do artigo 53.º | `null`, também se antes vendia com IVA ou tem fichas com taxa. Se deixar esse regime, só volta a ser perguntada depois da primeira fatura com IVA |
| Uma empresa parada | `null`, até voltar a trabalhar |
| Um administrador, ou quem só consulta, a partir de 1 de janeiro | O ano, até alguém o rever. A hora é a da empresa: nos Açores começa uma hora depois |
| Quem só volta em março, ou anos depois | O ano em que está, e nunca os que passaram |

**O que o ecrã faz**

- **Mostra-o no início, e nunca ao emitir.** Não impede nada, e fica lá até alguém responder.
- **Diz**, a um administrador: *"Em janeiro, alguns produtos podem ter mudado de taxa de IVA, e este programa não sabe quais. Confirme com o seu contabilista, e corrija as fichas dos artigos que mudaram."*
- **Nunca mostra uma lista de produtos suspeitos**, nem diz que algum mudou.
- **A um administrador** dá um caminho para os artigos, que se podem [ver por taxa](#ver-os-artigos-de-cada-taxa), e um botão para dizer que já os viu. Envia `reviewRates` com **o ano que a página mostrava**, e lê a empresa outra vez. Uma página aberta desde dezembro responde pelo ano anterior, e o novo continua por rever.
- **A quem só consulta** não dá o botão, e diz: *"Em janeiro, alguns produtos podem ter mudado de taxa de IVA, e este programa não sabe quais. Veja as fichas dos artigos, e diga a um administrador da empresa quais tem de corrigir."* Deixa de o ver quando ele responder. `reviewRates` só aceita administradores: se o contabilista o pudesse dar por visto, quem corrige as fichas nunca sabia.

Repetir `reviewRates` não faz mal, também depois de uma resposta perdida. Um ano que ainda não começou dá `invalid_fields`, em `/year`.

**O que não apanha:** uma lei que mude taxas a meio do ano. Quem já respondeu em janeiro não volta a ser avisado.

### Recibos

Não há rascunhos de recibos. O ecrã escolhe o identificador quando a pessoa começa a registar o que recebeu, envia o mesmo conteúdo a `checkReceipt` e a `issueReceipt`, com a data, o valor e a impressão digital que a verificação mostrou, e junta em `confirmed` o que a pessoa confirmou. `checkReceipt` devolve as mesmas três listas de um rascunho. Enquanto a data pedida não for válida, `date` vem a `null`. Se o recibo já existir, dá `already_issued`, mesmo com o mesmo conteúdo: é o que acontece a quem recarrega a página depois de perder a resposta, e o ecrã mostra-o com `getReceipt`.

- **Emitir pede a data que a pessoa viu.** `checkReceipt` aceita `date` a `null` e diz a de hoje. `issueReceipt` só a aceita escrita: o ecrã envia a que a verificação mostrou. Se não, a meia-noite podia passar entre ver e carregar no botão, e o recibo saía com um dia que ninguém viu, até noutro ano.
- **A pessoa escreve, por documento, quanto entrou (`received`) e quanto lhe retiveram.** O servidor soma os dois. Cada retenção diz de que documento é, em `document_id`, e um documento pode ter várias. A verificação devolve, por linha, o que se liquida (`settled`) e o que fica por receber (`outstanding_after`).
- **Com um só pagamento, a verificação aceita `amount` a `null`** e usa tudo o que se recebeu. `issueReceipt` só o aceita escrito: o ecrã envia o que `totals.received` mostrou.
- **Emitir leva em `seen` o `fingerprint` da verificação.** Duas pessoas podem estar a registar o mesmo pagamento, uma inteiro e a outra em parte, e as duas quantias cabem no que falta receber. Se algum dos documentos mudou depois da verificação, a resposta é `receipt_changed` e não sai recibo nenhum. O ecrã volta a verificar e mostra os recibos novos ao lado do que falta. Quem só abrir a página depois do primeiro recibo já o encontra na lista do documento, e aí não há recusa.
- **O mesmo identificador com o mesmo conteúdo dá o mesmo recibo.** Com outro conteúdo é `already_issued`, e o ecrã mostra o recibo que existe. Comparam-se a série, a data, a dispensa de retenção e, pela mesma ordem, as linhas, os pagamentos e as retenções. Os valores comparam-se como números: `"10.5"` é igual a `"10.50"`. Uma data a `null` é igual à que o recibo ficou a ter, mesmo que já seja outro dia. `confirmed` e `seen` não contam: foi este recibo que mudou o que falta receber.
- **Antes de começar um recibo, o ecrã mostra os recibos ativos do documento**, com `listReceipts` e o seu `document_id`. É a primeira defesa contra passar dois recibos do mesmo dinheiro.
- **Numerário numa venda de 3000 € ou mais pede confirmação** (`large_sale_in_cash`), com o texto da lei ([dúvida 5.29](duvidas-at.md)). Conta a venda toda, ou seja, a fatura com as notas dela, e não só o que se recebeu agora. Num recibo de várias faturas, basta uma. O ecrã nunca impede ninguém de continuar: o limite de um particular que não viva cá é outro, e o recibo tem de dizer o que se recebeu mesmo.
- **Um recebimento igual a outro pede confirmação** (`repeated_receipt`). Acontece se já houver um recibo ativo com o mesmo documento, o mesmo valor recebido nessa linha e a mesma data em algum pagamento. A retenção não conta: 300 euros com ela e 300 sem ela são o mesmo dinheiro. Numa linha só com retenção, compara-se o retido e a data do recibo. É para quem perdeu a página e começou outra vez. Repetir o mesmo identificador nunca o dá, porque devolve o recibo que existe. **`confirmed` não diz a linha:** confirmar um aceita todos os do mesmo pedido. Por isso, o ecrã mostra-os todos antes de a pessoa confirmar.
- **O que se recebeu e o que se liquidou não são o mesmo.** `settled` junta o que entrou e o que o cliente reteve. Uma fatura de 861 euros, dos quais 161 são de IVA, fica paga com 700 se o cliente retiver 161.
- **`payments` pode ir vazio** quando o recibo é só da retenção, por exemplo se alguém se esqueceu dela no anterior ([dúvida 5.14](duvidas-at.md)).
- **`outstanding` nunca é negativo.** Se uma fatura paga receber depois uma nota de crédito, fica a zero e o resto aparece em `to_return`. **O programa não regista devoluções**, por isso esse valor pode já ter sido devolvido, e o ecrã tem de o dizer. Se o cliente reteve imposto, `withheld` diz quanto no documento, e o ecrã avisa [como depois de uma nota](#notas-de-crédito-e-de-débito). Os dois primeiros também vêm em cada documento. `getDocument` diz ainda, em `outstanding_in_debit_notes`, o que falta receber em todas as notas de débito de uma fatura, com a mesma conta de `invoice_after`. É para comparar o antes e o depois de uma nota, e o ecrã nunca as soma. `outstanding` e `to_return` servem para se saber se ainda falta receber alguma coisa. Zero não quer dizer que alguém pagou: a fatura pode ter sido toda creditada. São `null` nas notas de crédito e no que foi anulado.
- **O que falta receber e o que há a devolver nunca vêm na mesma lista.** `listOutstanding` mostra só o que tem algo por receber. Com `filter=to_return`, mostra só o que tem algo a devolver.
- **Um adiantamento não é um recibo.** O que se recebe antes de entregar os bens ou de prestar o serviço pede uma fatura, no próprio dia. Por isso, um recibo refere sempre um documento que já existe, e quem recebeu a mais regista só a parte que o paga.
- **O que falta receber é o que ainda não tem recibo.** Se o cliente pagou e ninguém passou o recibo, a fatura continua na lista. O ecrã di-lo, para ninguém pedir o mesmo dinheiro outra vez.
- **`listOutstanding` sem cliente mostra os documentos de todos**, por páginas. É a única maneira de encontrar os de consumidores finais, que não têm ficha. Vão por data e, dentro dela, por número. Duas séries podem ter o mesmo número no mesmo dia, por isso o cursor leva também o identificador. Guarda a posição, e não o documento: se ele for recebido entre duas páginas, a seguinte continua no sítio certo.
- **Um documento em IVA de caixa aparece na lista**, com `cash_vat`, para ninguém o dar por perdido. Ainda não se pode receber.
- **Um cliente que esteja no regime de IVA de caixa pode pedir um recibo com o IVA separado**, mesmo que a fatura não seja desse regime. O programa ainda não o faz e não sabe que cliente o vai pedir. O ecrã avisa disso antes de emitir.
- **`waives_withholding` diz que a pessoa aproveita a dispensa de retenção.** O recibo leva então a frase que a lei fixa: "Sem retenção, nos termos do n.º 1 do artigo 101.º-B do Código do IRS." Vale para o reembolso de despesas e para quem prevê ganhar no ano menos do que o limite do artigo 53.º do Código do IVA. Neste segundo caso, não serve para comissões por intermediação na celebração de contratos, não a pode usar quem chegou a esse limite no ano anterior, e deixa de valer no mês a seguir a chegar lá. O programa não sabe quanto a pessoa ganhou, por isso é ela que o confirma. Pode ir ao lado de retenções sobre o resto. Se uma delas for de IRS ou de IRC, o papel põe "Na parte restante:" antes da frase, e `checkReceipt` avisa com `withheld_and_waived`, em `warnings` e nunca em `to_confirm`: pode ser engano, mas também pode estar certo.
- **`withholdingLaws`, em `codes.ts`, tem as leis que o ecrã propõe**, com o texto que vai no recibo. O ecrã diz cada uma por palavras simples e deixa escrever outra. A taxa (`percent`) só ajuda, sobre o valor sem IVA (IRS, 101.º, n.º 4): o programa não calcula a retenção nem a recusa por ela.
  - **`profession` é para quem tem uma profissão da tabela do artigo 151.º**, seja qual for o CAE, como quem programa. `services` é para os outros, e também para o código 1519 dessa tabela.
  - **`profession` não traz a taxa** (`null`): o Orçamento do Estado para 2027 deixa-a variar com o rendimento.
  - **As taxas que traz são as do continente.** O ecrã avisa quem está na Madeira ou nos Açores, onde podem ser menores.
  - **O NIF da empresa diz que leis mostrar primeiro.** O de uma pessoa singular começa por 1, 2, 3 ou 4 ([Decreto-Lei n.º 14/2013](https://files.diariodarepublica.pt/1s/2013/01/01900/0054200548.pdf), artigo 4.º, n.º 2): primeiro as do IRS. Nos outros, primeiro as do IRC. O ecrã nunca esconde nem recusa nenhuma, porque o algarismo não prova tudo.
  - **Uma sociedade que escolha uma lei do IRS está quase sempre enganada.** O ecrã pergunta antes de a aceitar, e diz que, em regra, ninguém retém nos serviços de uma sociedade ([dúvida 5.19](duvidas-at.md)).
  - **Há vendas em que não se retém:** bens, transportes, construção, alojamento e restauração. São atividades comerciais (IRS, 4.º, n.º 1), e a lista do 101.º só tem serviços, direitos e rendas. O ecrã di-lo antes de mostrar as leis, para ninguém usar `services` numa delas.
  - **Um cliente particular não retém.** A obrigação é de quem tem contabilidade organizada, por escolha ou por lei (101.º, n.º 1). O ecrã explica-o a quem responde.
  - **O recibo prova o que o cliente reteve, e não que o entregou às Finanças.** O ecrã não o dá por entregue.
- **Quando a retenção seria inferior a 25 euros, não se retém e o recibo não leva frase.** Os 25 euros são o valor da retenção, e não o do recibo. Como o programa não calcula a retenção, o ecrã não sabe quando calar a pergunta: explica as regras ao lado dela, incluindo a das comissões.
- **`listReceipts` com `document_id`** encontra os recibos de um documento, e diz em `of_document` quanto dele cada um liquidou. Um recibo de 2000 euros pode ter só 500 desta fatura. É o que o ecrã mostra a quem recebe `has_receipts`.
- **Anular é só para administradores.** O pedido leva o motivo, o que a pessoa viu do original e a confirmação de que ele não ficou com o cliente, e os avisos confirmados. `CancelDocument` e `Cancellation` servem também para [anular faturas e notas](#anular-uma-fatura-ou-uma-nota). **Um recibo de várias faturas põe-nas todas por receber outra vez.** Antes de o anular, o ecrã mostra quais são, e depois propõe um recibo novo para as que continuam pagas.
- **Cabem mais de 800 documentos num recibo**, ou 269 a 282 com uma retenção em cada um, conforme a lei e os valores, porque o programa lê até 64 KB por pedido. Acima disso é `too_large`, e o `detail` diz quantos cabem mesmo com a lei mais comprida da lista e valores até 99 999,99 €: 260 com uma só retenção em cada um e 800 sem retenções. Com duas em cada um, cabem cerca de 150. É o texto que o ecrã mostra.

O que vem da lei ou da AT, e o que é escolha nossa:

| Regra | De onde vem |
|---|---|
| Os meios de pagamento e os tipos de retenção | [Portaria n.º 302/2016](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Portaria_302_2016.pdf), anexo I, 4.4.4.10.1 e 4.4.4.16.1 |
| O total do recibo não desconta a retenção | A mesma portaria, 4.4.4.15.3 |
| Um recibo é de um só cliente | A mesma portaria, 4.4.4.13. Exigir a mesma ficha, e não só o mesmo NIF, é escolha nossa |
| Recibos de faturas e notas de débito | A [AT](https://info.portaldasfinancas.gov.pt/pt/apoio_contribuinte/questoes_frequentes/Pages/faqs-00082.aspx) diz como se registam (pergunta 2791). Também deixa mencionar uma nota de crédito da mesma fatura (2793): não o fazer é escolha nossa |
| Avisar de uma data futura e confirmar um relógio atrasado | Despacho n.º 8632/2014, 3.4.2 e 3.4.3 |
| Um recibo em IVA de caixa separa o IVA. O que se passa a um cliente que esteja no regime também, se ele o pedir | [Decreto-Lei n.º 71/2013](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto_Lei_71_2013.pdf), anexo, artigo 6.º, n.º 3. Ainda não fazemos nenhum dos dois: o primeiro é recusado, e do segundo o ecrã avisa |
| Um adiantamento pede fatura na data em que se recebe | Código do IVA, artigos [29.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva29.aspx), n.º 1, alínea b), e [36.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva36.aspx), n.º 1, alínea c) |
| A frase da dispensa de retenção | [Código do IRS](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/cirs_rep/Pages/irs101b.aspx), artigo 101.º-B, n.º 2, para as alíneas a) e b) do n.º 1. Os 25 euros são da alínea d), e quem não pode usar a a) está no n.º 3 |
| As leis e as taxas de `withholdingLaws` | [Código do IRS](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/cirs_rep/Pages/irs101.aspx), artigo 101.º, n.º 1, e [Código do IRC](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/CIRC_2R/Pages/irc94.aspx), artigo 94.º, n.ºs 1 e 4, lidos a 28 de dezembro de 2026. A renda recebida numa atividade é leitura nossa ([dúvida 5.18](duvidas-at.md)) |
| Em que vendas não se retém | O artigo 101.º, n.º 1, remete para as alíneas b) e c) do n.º 1 do [artigo 3.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/cirs_rep/Pages/irs3.aspx) do Código do IRS, e não para a a), das atividades comerciais e industriais que o [artigo 4.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/cirs_rep/Pages/irs4.aspx) enumera |
| Uma retenção é de um dos documentos do recibo (`not_in_receipt`) | Escolha nossa |
| Recusar um recibo se o que faltava receber mudou (`receipt_changed`) | Escolha nossa |
| No imposto do selo, `description` leva só o código da verba, como `22.2` (`not_an_item`) | A Portaria manda preenchê-lo com "o código da verba respetiva" (4.4.4.16.2). O papel escreve "verba 22.2". O servidor confere a forma dos códigos da [Tabela Geral](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/selo/Pages/ccod-selo-tabgiselo.aspx), lida a 29 de dezembro de 2026: números com pontos no meio, até três hoje, e aceitamos quatro. Não confere se a verba existe, porque a tabela muda. Recusar outro texto é escolha nossa. Um caso: mediação de seguros, menos Vida. A seguradora entrega o imposto e o mediador suporta-o ([Código do Selo](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/Cod_download/Documents/CIS.pdf), artigos 2.º, n.º 1, e), 3.º, n.º 3, o), e 7.º, n.º 1, b); verba 22.2, 2%) |
| Uma retenção diz sempre a lei em que se baseia (`description`) | A Portaria pede-o, mas não o torna obrigatório (4.4.4.16.2). Exigi-lo é escolha nossa, e o ecrã sugere o texto |
| Confirmar que o original de um recibo anulado não ficou com o cliente | Escolha nossa. A pergunta 2764 da AT di-lo dos "documentos", sem dizer se conta com os recibos ([dúvida 5.13](duvidas-at.md)). Pedir a quem o recebeu por email que o apague também |
| Um recibo pode ser só de uma retenção, sem meios de pagamento | Escolha nossa. Na Portaria, a forma de pagamento não é um campo obrigatório (4.4.4.10), mas a pergunta 2793 da AT diz que os recibos são "pelas importâncias embolsadas" ([dúvida 5.14](duvidas-at.md)) |
| O motivo de uma anulação | A Portaria dá-lhe 50 caracteres (4.4.4.9.3). Exigi-lo é escolha nossa |
| Um pagamento não é posterior ao recibo, nem o recibo anterior ao documento (`payment_after_receipt` e `before_document`) | Escolha nossa |
| Um pagamento não tem uma data que ainda não chegou, mesmo num recibo com data futura (`payment_in_future`) | Escolha nossa: um recibo é do que já se recebeu |
| Os pagamentos dão a soma do que se recebeu de cada documento (`does_not_add_up`) | Escolha nossa |
| O que se recebe e o que o cliente retém nunca passam do que falta (`more_than_outstanding`), nem nada de um documento em que já não falta receber (`nothing_outstanding`) | Escolha nossa |
| Confirmar um recebimento igual a outro | Escolha nossa |
| Cada documento vai numa só linha do recibo (`repeated_document`) | Escolha nossa |
| A consumidor final, um só documento por recibo | Escolha nossa: não se sabe se dois consumidores finais são a mesma pessoa |
| Não se anula um documento com recibos ativos (`has_receipts`) | Escolha nossa. O Despacho só o proíbe quando há notas (3.3.8, [dúvida 5.12](duvidas-at.md)) |
| Só um administrador anula | Escolha nossa |

As ligações para o Código do IRS, o Código do IVA e o Decreto-Lei n.º 71/2013 foram abertas a 28 de dezembro de 2026. As outras, a 27.

## Erros

Seguem a [RFC 9457](https://www.rfc-editor.org/rfc/rfc9457.html), com `application/problem+json`:

```json
{
  "status": 422,
  "code": "invalid_draft",
  "detail": "O rascunho ainda não pode ser emitido. Corrija os campos assinalados.",
  "errors": [
    {
      "code": "negative",
      "pointer": "/lines/2/unit_price",
      "line": 3,
      "field": "unit_price",
      "value": null,
      "detail": "Não pode ser negativo."
    }
  ],
  "to_confirm": [],
  "retry_after": null,
  "support_id": null
}
```

- Os programas usam o `code`. O `detail` é para pessoas, diz o que fazer e pode mudar.
- `value` tem o que o texto menciona, para o escrever noutra língua: o mínimo de caracteres em `too_short`, o primeiro dia possível em `date_before_last` e os caracteres que o PDF não sabe escrever em `cannot_print`, a soma das linhas em `does_not_add_up`, o que falta receber em `more_than_outstanding`, a data do documento em `before_document` e quantos euros são em `base_moves` e `vat_does_not_fit`. Os valores vão com ponto em `value` e com vírgula no texto. Em `locked_nif` e `locked_name`, `value` tem os caracteres que o PDF não sabe escrever, se os houver, e o texto não os diz.
- `line` conta a partir de 1. Num recibo também pode ser um pagamento ou uma retenção, e `field` diz qual: `payments.amount`.
- Não há `type` nem `title`. Sem um `type` próprio, a RFC quer em `title` o nome do código HTTP, que não diz nada a quem lê.
- O `pointer` vai sem o `#` que a RFC usa nos exemplos. É uma extensão nossa.
- `invalid_draft`, `invalid_receipt` e `invalid_fields` trazem todos os erros. `invalid_request` traz só o primeiro, porque a leitura pára aí. Aparece num separador que ficou aberto antes de uma atualização, e por isso manda copiar o trabalho e recarregar. Nunca repete o que recebeu, nem o nome de um campo desconhecido.

### Quando a resposta se perde

`problem` vem a `null` em dois casos:

- **Não houve resposta** (`outdated: false`): a ligação falhou, passou um minuto e meio, ou respondeu outro programa pelo caminho. O pedido pode repetir-se. O minuto e meio é só paciência: o servidor pode demorar mais, e desistir não o pára.
- **A página está desatualizada** (`outdated: true`): veio um sucesso em JSON, mas sem os campos que esta página conhece. Não vale a pena repetir, e pode não se ter gravado nada. O ecrã diz para copiar o que se escreveu, recarregar e procurar o que se pediu. Quem recarrega é a pessoa: a página nunca o faz sozinha. Uma rede que responda com o seu próprio JSON também cai aqui.

Um sucesso só conta se vier em `application/json`, com os campos todos. Um ficheiro só conta se vier em `application/xml`, com nome e até ao fim do XML, porque nem todos os browsers dão erro quando a ligação cai a meio: o minuto e meio é para o servidor o fazer, e depois tem um prazo que cresce com o tamanho. Um erro só conta se vier em `application/problem+json`, com a forma certa e um código que esse pedido possa ter. Ao emitir, o documento ou o recibo tem de ter o identificador que se enviou.

### Emitir sem dar dois documentos ao cliente

Vale para faturas e para recibos. Só muda o que identifica cada um:

| | Fatura | Recibo |
|---|---|---|
| O que não pode sair duas vezes | Uma venda | Um recebimento |
| O que a identifica | O rascunho | O identificador que o ecrã escolheu ao começar |
| Se o conteúdo for outro | `draft_changed`: o rascunho mudou | `already_issued`: o recibo já existe, com outros valores |

**Nenhuma recusa prova que um pedido perdido não emitiu.** O primeiro pode ainda estar à espera quando o segundo é recusado. Só um documento com esse identificador prova que saiu.

Uma venda é sempre o mesmo rascunho, e um recebimento é sempre o mesmo identificador. Pedir outra vez é sempre seguro, porque dá o mesmo documento. Por isso, o ecrã faz assim:

1. Se a resposta se perder, ou for `internal_error` ou `try_again`, repete o pedido poucas vezes, com pausas. Antes de cada tentativa, também da primeira, lê a sessão, e só pede se for ainda a mesma entrada.
2. Se ainda não tiver o documento, lê-o com o identificador. Se existir, mostra-o. Isto vale também quando a repetição recebe outra recusa qualquer, porque ela não diz o que aconteceu ao pedido perdido.
3. Se não o encontrar, mostra a última recusa, se houve alguma, com o seu `support_id`, e ao lado: "Não sabemos se o documento foi emitido. Carregue outra vez em «Emitir». Se já saiu, aparece o mesmo documento, e nunca um segundo. Se não, sai em nome de {nome}. Não crie outro rascunho." Num recibo: "Não sabemos se o recibo foi emitido. Volte a este recebimento e emita-o outra vez. Não comece outro."
4. Esse aviso fica até haver documento, mas só na página que fez o pedido, e para a mesma pessoa. Quem abrir o endereço outra vez, seja quem for, vê primeiro o que o servidor sabe: o documento, se existir. Se não existir, é a revisão normal, com o aviso de que alguém tentou emitir, que ainda não saiu e em nome de quem sairia agora. **Nunca lhe manda carregar outra vez**, porque a venda pode não ser sua. Se a leitura também for recusada, por exemplo com `signed_out` ou `other_entry`, o ecrã volta a procurar depois de a pessoa entrar.
5. **Com `other_entry`, não emite outra vez por sua conta**, porque a fatura leva o código de quem a emite. Primeiro mostra o nome com que está, e só repete se a pessoa o disser.

Uma recusa só se mostra sozinha, sem procurar o documento e sem o aviso, quando nenhuma resposta se perdeu nem houve `internal_error`.

Se a página estiver desatualizada, não repete. Mostra o aviso e, depois de a pessoa recarregar, começa no passo 2. **O identificador de um recibo só existe no ecrã**, por isso vai no endereço da página desde o início. Sem isso, recarregar perdia-o, e a pessoa começava outro recebimento.

**O documento pode não ser igual ao que a pessoa reviu**, se outra pessoa tiver mudado e emitido o mesmo rascunho antes. O ecrã mostra sempre o documento que veio, e não o que tinha.

**O ecrã não propõe outro rascunho para a mesma venda, nem outro identificador para o mesmo recebimento**, com duas exceções em que esse é o caminho certo:

- **`draft_deleted`:** um rascunho apagado não volta e já não pode ser emitido.
- **Um documento ou um recibo com `cancellation`:** foi anulado, e pedir outra vez dá sempre esse. O ecrã mostra que foi anulado.

Corrigir o que se enviou também é seguro. Num rascunho, a emissão bloqueia-o e volta a ler o que lá está. Se o conteúdo mudou, a impressão digital é outra, e o pedido antigo é recusado com `draft_changed`. Se o pedido antigo chegou primeiro, é a gravação que é recusada, com `draft_issued`. Num recibo, fica o pedido que chegar primeiro, e o outro recebe `already_issued`.

## Browsers

O mais antigo em que isto tem de funcionar é o Chrome ou o Edge 111 (março de 2023), o Firefox 119 (outubro de 2023) ou o Safari 16.4 (março de 2023). Quem marca o limite é [`toWellFormed`](https://developer.mozilla.org/docs/Web/JavaScript/Reference/Global_Objects/String/toWellFormed), que troca meio emoji por `�` antes de enviar. Sem isso, o JSON não era válido e a pessoa recebia um erro que não tinha a ver com o que escreveu. Palavras-passe e códigos nunca se trocam: se tiverem meio emoji, são recusados antes de seguir, com `invalid_characters` nesse campo.

Ficam de fora por serem mais recentes, segundo a MDN:

- [`AbortSignal.any`](https://developer.mozilla.org/docs/Web/API/AbortSignal/any_static): Chrome 116, Firefox 124 e Safari 17.4.
- [`URLSearchParams.size`](https://developer.mozilla.org/docs/Web/API/URLSearchParams/size): Chrome 113, Firefox 112 e Safari 17.
- [`Uint8Array.fromBase64`](https://developer.mozilla.org/docs/Web/JavaScript/Reference/Global_Objects/Uint8Array/fromBase64), que serviria para abrir o PDF: Chrome 140, Firefox 133 e Safari 18.2. Usa-se `atob`.

## O que é promessa

- **`/app` não é público e muda com os ecrãs**, sem aviso nem versão. Não faças uma integração com estes pedidos.
- **`/api/v1` será o contrato público** e ainda não existe. Terá versão: juntar campos não a muda, retirar ou mudar o sentido de um obriga a `/api/v2`. Nunca emite nem anula.

## O que o servidor HTTP tem de garantir

O contrato não apanha isto sozinho. O [programa](servidor-http.md) já o faz, e os testes dele conferem cada resposta com `Request::is_answer`:

- que cada pedido responde com o tipo, o código HTTP e os erros da tabela. `Request` obriga a tratar todos os pedidos;
- que os valores são conferidos depois de `read`, incluindo o carácter U+0000;
- que um `after` que não veio de uma página anterior é `invalid_request`;
- que `is_taxable_person` a `null` chega a `CustomerContent` como `Some(None)`. `None` quer dizer "deixa como está", e assim nunca se voltava a "não se sabe";
- que `signing_unavailable` só vem de uma assinatura nova, de um documento ou de um recibo. Uma chave desconhecida, ao conferir um documento que já existe, é `internal_error`, porque repetir não muda nada;
- que `key_reused` e `key_not_proved` só vêm de emitir, também um recibo. São `IssueError::KeyReused` e `IssueError::KeyNotProved`: a chave que assina tem um número que [já é de outra](base-de-dados.md#uma-chave-trocada-ou-um-documento-alterado), ou que ainda não se sabe de qual é. Não se gastou nenhum número, e repetir não muda nada;
- que emitir um rascunho apagado responde `draft_deleted`, e `not_found` só se ele nunca existiu;
- que gravar com `saveDraft` um rascunho que seja uma nota é recusado com `other_draft`, porque apagava o que ela corrige, e que `saveNote` recusa o de uma fatura;
- que os problemas de `saveNote` dizem o lugar no que a pessoa enviou, e não no rascunho que o servidor faz com isso;
- que dois pedidos com o mesmo identificador de recibo, ao mesmo tempo, dão um só recibo;
- que `issueReceipt` volta a conferir tudo o que `checkReceipt` disse, porque o que falta receber pode ter mudado entretanto.

Ficam de fora os recibos em IVA de caixa ou pedidos por clientes desse regime, registar devoluções e as credenciais de serviços. `/health` não está na tabela, porque nenhum ecrã o usa.

## Porquê assim

Comparámos quatro maneiras a 27 de dezembro de 2026, com o mesmo servidor, o mesmo ecrã e três pedidos: entrar, gravar um rascunho e emitir. Em cada uma pusemos seis erros no servidor, um de cada vez. O critério, escrito antes, era quantos rebentam a compilação ou um teste sem ninguém reparar neles. Em empate, menos dependências e menos ficheiros.

Todas as colunas têm os mesmos exemplos em JSON, conferidos por testes. Entre parênteses está o que se apanha sem eles.

| Erro posto de propósito | À mão | `ts-rs` | `ts-rs` e tabela | `utoipa` e `orval` |
|---|---|---|---|---|
| Campo com outro nome | sim (não) | sim (sim) | sim (sim) | sim (sim) |
| Campo obrigatório que passa a opcional | **não** (não) | sim (sim) | sim (sim) | sim (sim) |
| Dinheiro em número | sim (não) | sim (sim) | sim (sim) | sim (sim) |
| Erro novo sem descrição | sim (não) | sim (sim) | sim (sim) | sim (sim) |
| Código HTTP de um erro trocado | sim (não) | sim (não) | sim (não) | sim (não) |
| Pedido removido | **não** (não) | **não** (não) | sim (sim) | sim (sim) |
| **Total** | **4 (0)** | **5 (4)** | **6 (5)** | **6 (5)** |
| Crates a mais, contando as indiretas | 0 | 6, só nos testes | 6, só nos testes | 7 |
| Pacotes de npm a mais | 0 | 0 | 0 | 91 com o TypeScript |

As duas últimas empatam. **Ficou o `ts-rs` com a tabela**, por ter menos dependências: não entram no programa e não é preciso Node para gerar os ficheiros. Também experimentámos trocar o código HTTP de um sucesso, que não estava no critério: só a tabela deu por isso. No `utoipa`, o código escreve-se ao lado da função e nada o compara com o que ela responde.

Repetimos os erros neste código, com um ecrã de ensaio, e foram todos apanhados, tanto antes como depois de voltar a gerar os ficheiros. Enquanto não houver ecrãs, um campo de uma resposta que passe a opcional só é apanhado antes de gerar.

**O que ficou de fora, e porquê**

- **`openapi-typescript` 7.13.0 e `@hey-api/openapi-ts` 0.99.0** não correm com o TypeScript 7.1.2: os dois param com um `TypeError`.
- **`orval` 8.57.0** funciona com o TypeScript 7. Traz 27 dependências diretas, e um campo que em Rust pode ser `null` passa a poder faltar sem aviso.
- **`utoipa` 6.0.0** volta a ser candidato quando houver `/api/v1`, porque um contrato público precisa de um ficheiro OpenAPI. A tabela não o impede.
