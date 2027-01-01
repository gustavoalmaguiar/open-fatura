# Base de dados

O código está em [`servidor/`](../servidor). Este documento diz como a base de dados está feita e porquê.

A regra geral é esta: o que nunca pode falhar está na própria base de dados. Assim, um erro na aplicação não chega para estragar um documento.

## Tabelas

| Tabela | O que guarda | Muda? |
|---|---|---|
| `companies` | Empresa, NIF, morada, fuso horário | Sim, menos o NIF |
| `users`, `memberships` | Pessoas, e o nome, o papel e o código de cada uma em cada empresa | Sim. O código nunca muda nem se reutiliza (Despacho n.º 8632/2014, 3.3.6) |
| `series` | Tipo, código, código de validação da AT, se é de IVA de caixa, último número usado | Só o último número, de um em um, e o fecho |
| `customers`, `products` | Fichas, com a revisão. A de um artigo tem também o preço e o IVA habituais, e quando se juntou ([só para uma pergunta](#rever-as-taxas-uma-vez-por-ano)) | Sim. Depois do primeiro documento, com os bloqueios do Despacho (3.3.3 a 3.3.5) |
| `customer_emails` | O email de cada cliente, e o que ele respondeu sobre receber lá os documentos | Só para apagar um endereço que não prova nada. Cada mudança é uma linha nova, e conta a última |
| `drafts`, `draft_lines`, `draft_payments`, `draft_withholdings` | Rascunhos, que podem estar incompletos, com a revisão e quem os escreveu. Os de uma venda também têm o que já se recebeu e o que o cliente reteve | Sim, e apagam-se |
| `deleted_drafts` | O identificador de cada rascunho que já não existe, emitido ou apagado, e quem o tinha escrito | Nunca. Só se acrescenta |
| `documents`, `document_lines` | Documentos emitidos, com uma cópia dos dados de quem emite, do cliente, dos artigos e das taxas. Cada linha de uma nota diz que linha de que fatura corrige, e porquê | **Nunca** |
| `document_payments`, `document_withholdings` | Só de uma fatura-recibo: como se recebeu, em que dia, e o que o cliente reteve | **Nunca** |
| `document_sheets`, `receipt_sheets` | O que o papel de cada documento e de cada recibo diz | **Nunca** |
| `series_before_sheets` | O último número de cada série que se emitiu sem folha | **Nunca** |
| `cancellations` | Quem anulou, quando e porquê. Uma por documento, no máximo | Nunca. Só se acrescenta |
| `receipts`, `receipt_lines`, `receipt_payments`, `receipt_withholdings` | Recibos emitidos: que documentos liquidam, como se recebeu e o que o cliente reteve | **Nunca** |
| `receipt_cancellations` | O mesmo que `cancellations`, para os recibos | Nunca. Só se acrescenta |
| `sent_emails` | Cada documento e cada recibo que alguém enviou por email, para que endereço, e o que o servidor de email respondeu | Só para gravar a resposta, marcar um engano e apagar o endereço quando já nada o pede, uma vez cada |
| `audit_log` | Ações sensíveis | Nunca. Só se acrescenta |
| `signing_keys` | Que chave é cada versão, com a própria chave pública. É da instalação, e não de uma empresa | Nunca. Só se acrescenta |
| `integrity_failures` | Alterações encontradas em documentos emitidos, e quem fechou cada uma | Uma vez, para fechar com um relatório |
| `failure_reports` | Os relatos técnicos assinados por quem produz o programa, cada um com as falhas a que responde | **Nunca** |
| `sign_ins` | Nome de entrada de cada pessoa e um resumo da palavra-passe | Sim |
| `sessions`, `access_codes`, `failed_sign_ins` | Sessões, códigos de uso único e tentativas falhadas, só com resumos | Sim, e apagam-se depois de acabarem |

O estado de uma fatura calcula-se: está anulada se houver uma linha em `cancellations`. `Issuer::issue` e `Issuer::cancel` são as únicas formas de a aplicação criar documentos e anulações.

Os recibos só se criam com `Issuer::issue_receipt`, e só se anulam com `Issuer::cancel_receipt`. Também se calcula se uma fatura está paga. `document_balance` dá o que já foi creditado, o que os recibos liquidaram, o que falta e o que há a devolver. As notas e os recibos anulados não contam, e o que falta nunca é negativo.

O documento fica com o identificador do rascunho de onde veio. É isso que impede que um rascunho dê duas faturas.

## Contas

| Conta | Para quê | O que não consegue fazer |
|---|---|---|
| `open_fatura_owner` | Criar a base de dados de cada empresa, e criar e mudar as tabelas | Alterar ou apagar documentos, ver linhas sem dizer a empresa |
| `open_fatura_app` | A aplicação | O mesmo, e também ver uma empresa sem a sessão de alguém que lá trabalhe, escrever diretamente em documentos ou em pessoas e empresas, ou mudar o último número de uma série |
| `open_fatura_access` | Ser dona das funções que sabem quem trabalha em que empresa. Ninguém se liga com ela | Ler documentos, clientes, artigos ou rascunhos. Dos documentos, só sabe de que empresa é cada linha, para a verificação contar as que são de outra |
| `open_fatura_checks` | A verificação diária: listar as empresas e ler os documentos de uma de cada vez | Emitir, anular, ler clientes, rascunhos ou pessoas. Só escreve em `integrity_failures`, para parar uma empresa, e em `signing_keys`, para dizer uma vez que chave é uma versão antiga |

**O programa confia em tudo o que está dentro de uma base da `open_fatura_owner`**, e corre o que lá encontrar com os direitos dela. Não restaures em nome dela uma cópia de origem duvidosa, nem dês a outra conta o direito de passar por ela.

Nenhuma pode ser superutilizador nem ter `BYPASSRLS`. A separação entre empresas não se aplica a essas contas, e as migrações recusam-nas.

A dona das tabelas pode passar a `open_fatura_access` para criar as funções, mas não herda dela (`with inherit false`). Mais nenhuma conta pode pertencer a `open_fatura_access`. No Postgres, quem herda de uma conta fica também com as regras dela, e a dona das tabelas passaria a ver as pessoas de todas as empresas sem dar por isso. A migração recusa uma instalação sem isto, e diz para correr outra vez o `servidor/setup.sql`.

### Atualizar uma instalação que já tinha pessoas

1. Corre `servidor/setup.sql` outra vez, como administrador do Postgres: `psql -d postgres -f servidor/setup.sql`. Cria as contas que faltam.
2. Corre as migrações com `open-fatura migrate`, que se liga com a conta `open_fatura_owner`.
3. Com a mesma conta, `open-fatura list-companies` dá o identificador de cada empresa.
4. `open-fatura invite-administrator` dá um código. O código de utilizador tem de ser novo, mesmo que seja para a mesma pessoa, porque os antigos nunca se voltam a usar.
5. O administrador usa o código, entra, convida os outros e retira as pessoas antigas.

Os documentos antigos ficam com o código de quem os emitiu.

## Proteções

- **A aplicação cria séries por uma função,** `create_series`, e não escreve na tabela. A função pergunta à sessão quem é o administrador e de que empresa, espera por quem esteja a criar outra ou a repor uma cópia, e grava a série e o registo ao mesmo tempo. O comando grava pela mesma.
- **Só séries de formação, sem certificado.** `series.training` só aceita verdadeiro, e `series.certificate` só aceita `0`. Para emitir faturas reais, depois da certificação, é preciso uma migração nova. Uma terceira regra fica quando essas duas saírem: uma série que não seja de formação tem sempre um certificado (`series_real_with_certificate`).
- **O que um documento diz de si vem da série, e não do programa que o imprime** (`servidor/src/mode.rs`): o aviso e a marca de formação, de quem são os dados do cabeçalho, e o certificado do QR. A série guarda o certificado que o programa tinha quando a criou, e isso nunca muda. Assim, a 2.ª via repete o original (Despacho, 2.2.15). O programa só conhece um caso, a formação sem certificado: se alguém mudar a série na base de dados, nada se emite, imprime nem exporta. O que falta está em [Antes de haver certificado](#antes-de-haver-certificado).
- **Numeração sem falhas.** Um documento só entra se levar o número a seguir ao último da sua série, e é essa entrada que faz avançar a série. Vale para qualquer conta.
- **Documentos que não mudam.** Um gatilho recusa alterar, apagar ou esvaziar as tabelas, seja qual for a conta. Outro recusa juntar linhas a um documento que já existe.
- **IVA de caixa numa série própria.** As faturas deste regime "devem ter uma série especial" ([Decreto-Lei n.º 71/2013](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto_Lei_71_2013.pdf), anexo, artigo 6.º, n.º 1). O regime é da série e não da empresa, porque há vendas que ficam de fora, como as feitas a consumidores (artigo 1.º, n.º 3). Escolher a série certa para cada venda fica para os ecrãs.
- **Fichas bloqueadas pelo uso.** O primeiro documento marca o cliente e os artigos. A partir daí, a base de dados aplica os bloqueios do Despacho.
- **Empresa parada.** Enquanto houver uma falha aberta em `integrity_failures`, a empresa não recebe documentos nem anulações. Só a conta que cria as tabelas a pode fechar, com um relatório que não esteja em branco. É a única mudança que uma falha aceita, e só acontece uma vez. Nessa mesma mudança pode dizer quem a fechou e com que relato assinado, de `failure_reports`: esse relato tem de ser da mesma empresa e nomear a falha. Um segundo relato sobre a mesma falha junta-se à tabela, e não muda nada nela. Quem o traz é o [`reopen-company`](servidor-http.md#reabrir-uma-empresa-parada), que ainda não aceita nenhum, porque falta a chave de quem os assina. Por isso, uma empresa parada continua parada. Isso é regra nossa. Parar a empresa é da lei ([Decreto-Lei n.º 28/2019](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto_Lei_28_2019.pdf), artigo 11.º, n.º 2, alínea c)).
- **Uma empresa de cada vez.** Cada base de dados só aceita uma empresa, porque a AT não admite que partilhem bases de dados nem tabelas ([dúvida 4.4](duvidas-at.md)). Os nomes das bases não dizem de quem são, e não há nenhuma lista comum. O programa só entra nas que são da conta `open_fatura_owner`, porque outra pessoa pode dar o mesmo nome a uma dela, e lê de cada uma que empresa lá está (`servidor/http/src/databases.rs`). A migração `0016_one_company.sql` recusa uma segunda, seja qual for a conta. As regras por empresa ficam, para o caso de o programa se ligar à base errada: a empresa que ele procura não está lá, e não recebe nada. Cada transação diz de que empresa é, com `open_fatura.company_id`. Sem isso, não aparece nada e não se escreve nada. O valor de `open_fatura.company_id` define-se com um parâmetro, nunca no texto da consulta. Os filtros continuam a usar `current_company()`. As ligações entre tabelas incluem sempre a empresa, porque as chaves estrangeiras não obedecem a esta separação.
- **Só com a sessão de alguém da empresa.** A transação diz também que sessão é, em `open_fatura.session`, com o SHA-256 do seu valor. Em cada consulta da aplicação, a base de dados confere se a sessão está aberta e se a pessoa trabalha nessa empresa. Um pedido que se esqueça de o verificar é recusado. Os identificadores das empresas aparecem em endereços, e a separação não pode depender de ninguém os conhecer.
- **Só uma pessoa emite e anula.** Um gatilho em `documents` e em `cancellations` exige uma sessão, e que o código no documento seja o da pessoa que a abriu. Nem a dona das tabelas escapa a isto.
- **Três papéis.** Quem é `admin` faz tudo, incluindo anular e gerir as pessoas. Quem é `member` emite. Quem é `reader` só vê, exporta e pede o PDF, como um contabilista. Se para exportar fosse preciso ser administrador, o contabilista podia ficar com a conta do cliente. A base de dados recusa qualquer alteração de quem só lê.
- **Valores exatos.** Dinheiro e quantidades estão em `numeric` sem casas fixas. Um `numeric(12,2)` arredondaria sem avisar.

## Entrar

As regras estão em [`0007_access.sql`](../servidor/migrations/0007_access.sql) e, para gerir as pessoas e a empresa, em [`0015_people.sql`](../servidor/migrations/0015_people.sql). `servidor/src/access.rs` trata do que tem de ser aleatório e do Argon2id.

**Quem decide é a base de dados.** A aplicação pede o sal de um nome, calcula o Argon2id (19 MiB, 2 passagens, 1 via, o mínimo da [OWASP](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html)) e envia um resumo do resultado. A base de dados diz se está certo e abre a sessão. Assim, os resumos das palavras-passe nunca saem de lá, e a aplicação não consegue abrir sessões em nome de ninguém sem a palavra-passe certa.

- **Palavra-passe:** entre 15 e 128 caracteres, sem obrigar a símbolos ([NIST SP 800-63B-4](https://pages.nist.gov/800-63-4/sp800-63b.html), 3.1.1.2). Os acentos podem vir escritos de duas maneiras, conforme o aparelho, e contam como iguais.
- **Tentativas:** contam por nome de entrada, em cada empresa. À quinta falha seguida espera-se 1 minuto, depois 2, 4, 8 e, no máximo, 15. Nunca há um bloqueio permanente, ou qualquer pessoa podia trancar outra. Um nome que não existe tem a mesma resposta, o mesmo cálculo e a mesma contagem.
- **Sessão:** 32 bytes aleatórios que só o browser guarda. Dura até 12 horas, ou 60 minutos sem uso. Uma instalação só pode encurtar estes prazos. Mudar a palavra-passe termina todas as sessões.
- **Segredos fora do Postgres.** Os parâmetros de uma consulta podem ir parar aos registos do servidor. Por isso, a base de dados só recebe o SHA-256 da sessão e dos códigos, e nunca os próprios. O mesmo vale para o nome de entrada ao entrar, porque há quem escreva lá a palavra-passe por engano. Ao aceitar um convite, o nome tem de seguir como é. Por isso, `setup.sql` tira os parâmetros da aplicação dos registos, o que só um superutilizador consegue fazer.

**Códigos de uso único.** É assim que se entra pela primeira vez e que se recupera o acesso. Quem entrega o código nunca escolhe nem vê a palavra-passe (Despacho, 3.1.1, [dúvida 5.8](duvidas-at.md)). Um convite dura 72 horas e uma recuperação 24.

- **A primeira pessoa** de uma empresa recebe o código de quem gere a instalação, com `open-fatura create-company`. De propósito, não se pode fazer isto por um ecrã: a empresa ficava para quem o abrisse antes dos outros.
- **Convidar** é escolher o nome, o papel e o código de utilizador (`SourceID`). O nome de entrada é sempre a pessoa que o escolhe. Convidar outra vez a mesma pessoa, com o mesmo código, nome e papel, dá um código de acesso novo ao mesmo convite, e o anterior deixa de servir. Se a pessoa estiver a entrar nesse momento com o primeiro, espera-se por ela, e a resposta é que o código de utilizador já é de alguém. Com outro nome ou outro papel é recusado, enquanto o primeiro convite estiver dentro do prazo. À quinta vez que escolher um nome que já existe, o convite deixa de valer. Ao fim de 20 desses nomes num dia, ninguém entra nessa empresa com um convite até ao dia seguinte. Senão, os convites serviam para descobrir quem usa o programa. Quem volta a uma empresa, com o nome e a palavra-passe que tinha, fica também com o código que tinha.
- **Retirar um convite** que ninguém usou faz com que o código deixe de servir. Se alguém estiver a usá-lo nesse momento, espera-se para saber, e quem o quis retirar fica a saber que a pessoa entrou. Cada convite tem um identificador, para se poder falar dele sem o código nem o resumo do código.
- **Repor o acesso** tem três comandos. Cada um faz uma coisa inteira, e a ordem em que se usam não estraga nada:

  | Situação | Comando | O que faz |
  |---|---|---|
  | Outra pessoa pode conhecer a palavra-passe | `open-fatura reset-access`, por quem gere a instalação | Termina as sessões e dá um código novo. A palavra-passe antiga deixa de servir. Acabam os códigos por usar, tanto os da pessoa como os que ela deu a outros |
  | A pessoa esqueceu-se dela | `offer_recovery`, por um administrador | Dá um código. **Não termina nada:** a palavra-passe antiga e as sessões continuam até o código ser usado |
  | É altura de a mudar | `require_new_password`, por um administrador, ou `open-fatura expire-password`, por quem gere a instalação | Termina as sessões e os códigos por usar que a pessoa deu a outros, de convite ou de recuperação. A palavra-passe antiga só serve para escolher outra |

  `reset_access` não faz tudo:

  1. Se a pessoa a afastar é administradora da mesma empresa, retire-a primeiro, na aplicação. Um administrador pode sempre gerar outro código.
  2. Se a conta reposta era de um administrador, veja em `audit_log` quem entrou com códigos dela.

  Um administrador só chega às contas da sua empresa, porque cada uma tem as suas. A aplicação não consegue chamar as funções dessa pessoa. Ninguém gera um código para si próprio: para mudar a sua palavra-passe, é preciso saber a atual.
- **Quem gere a instalação** encontra as empresas e as pessoas com `open-fatura list-companies`, que diz também com que nome cada uma entra.
- **Quem aceita um convite** perde os códigos de recuperação que tinha por usar. Um administrador que sai, ou que deixa de o ser, leva consigo os convites que fez. O mesmo acontece quando alguém muda ou recupera a palavra-passe.
- **Os administradores veem quem está na empresa** e os convites por aceitar, com `Access::people`. O nome de entrada não vem nessa lista, porque só a pessoa precisa dele.
- **O email da empresa** (`0041_company_email.sql`) recebe as respostas dos clientes. Quem o mudasse ficava com elas, por isso só um administrador o pode fazer, por uma função própria, e fica registado quem foi. O endereço não vai para o registo: pode ser o de uma pessoa, e de lá nada sai. Quem abre os dados da empresa vê quem o mudou por último, e quando.
- **O email da empresa não vai no SAF-T**, porque todos os documentos são de formação. O cabeçalho do ficheiro tem então os dados de quem produz o programa (Despacho n.º 8632/2014, 1.5), e com o email da empresa dizia o NIF de um e o email de outro. Com documentos verdadeiros, tem de ir (Portaria n.º 302/2016, anexo I, 1, alínea d), e 1.21).
- **Mudar ou retirar uma pessoa, ou mudar os dados da empresa, leva a revisão que se leu.** Sem isso, um ecrã antigo podia devolver o papel de administrador a quem acabou de o perder, e um pedido repetido podia retirar quem já tinha voltado. Repetir o mesmo conteúdo resulta com qualquer revisão, porque a primeira resposta pode ter-se perdido.
- **Uma empresa fica sempre com um administrador** que consiga entrar. Depois de `reset_access`, um administrador só volta a contar quando usar o código.

Quem espera por um bloqueio volta a ler a sessão depois dele. Senão, um pedido feito antes de alguém sair ainda contava. A ordem dos bloqueios é sempre a mesma, e está escrita na migração.

As mudanças de permissões ficam em `audit_log`, com o código de quem as pediu, e não se apagam. A aplicação só lá escreve por si uma lista fechada de ações, como a de ter exportado. Para os registos de entrada não encontrámos prazo na lei, embora haja quem a possa ler de outra maneira ([dúvida 5.11](duvidas-at.md)). Os prazos são escolha nossa: as tentativas apagam-se ao fim de 1 dia, e as sessões e os códigos 90 dias depois de acabarem. `Access::forget_old` faz isso, e tem de correr todos os dias.

### Uma sessão que acaba a meio

Sem sessão, a base de dados nunca esconde linhas: dá um erro. Só responde vazio se não houver mesmo nenhuma linha para mostrar. Para isso não parecer que alguma coisa desapareceu, cada operação começa por conferir a sessão à parte. A diferença é importante. Numa transação normal, cada consulta vê o que foi gravado até esse momento. Se alguém saísse noutro separador durante uma emissão, uma resposta vazia faria parecer que os documentos da empresa tinham desaparecido, e a empresa parava.

- **A meio de uma emissão**, nada se grava e o número não se gasta.
- **A meio de uma exportação**, a leitura continua, porque é de uma fotografia tirada antes. No fim, antes de registar quem exportou, a sessão e o papel conferem-se outra vez. Se já não servirem, não há ficheiro.

Conferir a sessão custa mais uma leitura por consulta, e uma nota de crédito faz muitas. As medições mais abaixo são de antes disto.

Cada linha de `audit_log` guarda o identificador da sessão, que não é o seu valor e não abre nada. É a base de dados que o escreve. Cada emissão também lá fica.

## Emitir uma fatura

O número, a hora, a assinatura e a gravação estão na mesma transação. Se um passo falhar, nada fica gravado e o número não se gasta.

1. **Bloqueia o rascunho** e lê o que ele leva da empresa, do cliente e dos artigos. Se o rascunho já deu uma fatura, devolve essa fatura.
2. **Compara com o que a pessoa viu.** Quem emite envia a impressão digital do que estava no ecrã. Se alguma coisa mudou entretanto, incluindo o nome do cliente ou a unidade de um artigo, a emissão é recusada. Um rascunho sem data também muda à meia-noite.
3. **Bloqueia a série.** Quem chegar a seguir espera. Só depois disso se lê a hora e o último documento.
4. **Confere o último documento:** a série, o número, a assinatura e o resumo do conteúdo. Se algum falhar, a empresa inteira deixa de poder emitir (Decreto-Lei n.º 28/2019, artigo 11.º, n.º 2, alínea c)).
5. **Confirma que o documento cabe no SAF-T**, antes de o assinar.
6. **Pede confirmação** se a data for futura, se o relógio estiver atrasado ou se alguém escreveu uma taxa de IVA diferente da que conhecemos. A ordem verifica-se em UTC. A confirmação fica em `audit_log`.
7. **Pede a assinatura** ao programa de assinatura e confere-a com a chave pública. Confirma também que o código QR se consegue escrever.
8. **Grava.** Uma função da base de dados insere o documento e as linhas e apaga o rascunho. É a única forma de a aplicação criar um documento.

O programa de assinatura tem 5 segundos para responder. Quem espera pela série desiste ao fim de 10. Cada assinatura usa uma ligação nova, para nunca receber a resposta atrasada de outro documento.

## Emitir uma fatura-recibo

Uma fatura-recibo (`FR`) é uma fatura que diz que já foi paga. Emite-se como as outras, com o mesmo número, a mesma assinatura e a mesma transação. O que tem a mais são os pagamentos e as retenções do rascunho, que passam a dizer sempre quanto e em que dia.

**As tabelas conferem outra vez**, seja quem for a escrever (`check_paid`, em `0034_invoice_receipts.sql`):

- só uma `FR` tem pagamentos, e tem de os ter;
- pagamentos e retenções dão o total, ao cêntimo;
- cada pagamento é do dia de cada linha, e nunca depois do documento;
- não há nenhuma em IVA de caixa;
- depois de gravada, não aceita mais nenhum.

**O resumo guarda como se pagou, e a assinatura não.** A assinatura só cobre o total. Por isso a verificação volta a somar: se alguém trocar um pagamento e refizer o resumo, o total deixa de bater certo e a empresa pára. Fora da soma, nada o mostra a quem refizer também o resumo: o meio de pagamento, o dia, a lei, o imposto (IRS, IRC ou Selo), a frase da dispensa, ou uma parte que passe do que se recebeu para o que se reteve. É o mesmo que num recibo, e só a assinatura do programa o podia impedir. Os documentos de antes não têm nada disto no resumo, que fica igual.

**Pede quatro confirmações**, que ficam em `audit_log`:

| Aviso | Quando |
|---|---|
| `paid_earlier` | A venda e o pagamento foram antes do documento |
| `may_pay_invoice` | O cliente tem por receber uma fatura ou nota de débito do mesmo valor. Se é esse dinheiro, a venda ficava faturada duas vezes. |
| `repeated_payment` | Já há um recibo ou outra fatura-recibo deste cliente, com o mesmo valor recebido e um pagamento no mesmo dia. O que foi anulado não conta |
| `large_sale_in_cash` | Uma parte foi em numerário, e o total é de 3000 € ou mais. Um recibo pede a mesma, e lá conta a fatura com as notas dela (`sale_total`). É leitura nossa da lei ([dúvida 5.29](duvidas-at.md)) |

A segunda e a terceira são escolha nossa, e veem só os últimos 200 documentos e os últimos 200 recibos do cliente: a série fica bloqueada enquanto se procura. Uma dívida mais antiga do que esses não avisa. Também não avisa se duas pessoas emitirem o mesmo dinheiro ao mesmo tempo, em séries diferentes: nenhuma vê a da outra. São só avisos, e prender mais do que a série atrasava todos. A um consumidor final não se perguntam: duas vendas iguais no mesmo dia são normais numa loja.

**Depois de emitida, nada fica por receber.** Uma nota de crédito passa toda para "a devolver". Uma nota de débito é uma dívida à parte, com o seu recibo. Um recibo sobre a própria fatura-recibo é recusado (`paid_when_issued`): era do mesmo dinheiro.

**Se saiu errada** e o original voltou, anula-se e emite-se outra. Se não se recebeu o dinheiro, a nova é uma fatura. Se o original não voltou, credita-se, mas a nova tem de dizer que documento corrige ([Ofício-Circulado n.º 25131/2026](fontes-da-lei.md), 66), e o rascunho não tem onde o escrever. Por isso o programa não manda fazê-lo à mão: diz para falar com o contabilista. Ainda não a troca por outra num só passo (`invoice_receipt_stays`), nem a [recupera](#recuperar-uma-fatura-que-a-cópia-perdeu) se uma cópia a perder. Ver as [dúvidas 5.26 e 5.28](duvidas-at.md).

**No SAF-T** vão `Payment` e `WithholdingTax`, e o total não muda. Uma anulada sai igual, só com o estado `A` ([pergunta 2798](fontes-da-lei.md)). No código QR, o que se reteve vai no campo `P`.

**Retenção e dispensa na mesma fatura-recibo** só combinam se uma parte tiver outra regra ([Código do IRS](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/cirs_rep/Pages/irs101b.aspx), artigo 101.º-B, n.º 1). O reembolso de despesas dispensa-se sozinho (alínea b)), e as comissões pela intermediação de contratos nunca se dispensam (alínea a)). O programa avisa (`withheld_and_waived`), não impede, e o papel põe "Na parte restante:" antes da frase da lei. Um recibo faz as duas coisas da mesma maneira. Só os recibos de antes de haver [folha](#imprimir-um-documento) continuam sem essas três palavras, também na 2.ª via, porque o original pode já ter saído sem elas.

**No papel** lê-se "Pago" e o dia, e "Nada a pagar". Com retenção não se escreve a segunda parte, porque o cliente ainda tem de entregar ao Estado o que reteve. Nunca diz "Este documento não serve de fatura", que é só dos recibos.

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
| O IVA de cada taxa e o total de uma nota não passam o que resta da fatura, já com as correções de IVA. A base pode passar, quase sempre por menos de um cêntimo, para os totais somarem | Despacho, 3.2.7. A folga da base é leitura nossa ([dúvida 7.1](duvidas-at.md)) |
| Os totais das notas de crédito, somados, dão o da fatura quando as linhas não têm mais nada, e nenhuma nota fica abaixo de zero | Regra nossa ([dúvida 7.1](duvidas-at.md)); Despacho, 2.2.6 |
| A base e o IVA têm entre duas e dez casas decimais, e só o total se arredonda, uma vez | Despacho, 2.6.7 e 3.2.3; resposta da AT ([3.4](duvidas-at.md)). As dez casas são escolha nossa |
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

**Creditar tudo.** Quem escolhe creditar o que resta não escreve linhas: `servidor/src/note.rs` faz uma por cada linha da fatura, com o preço e o desconto dela. A fatura fica a zero, mesmo depois de outras notas. Se um preço não acabar, como um terço, leva só as casas decimais precisas para isso. O rascunho guarda as linhas, e não a escolha.

**Corrigir só o IVA.** Se a taxa estava errada, a nota corrige o imposto e não mexe no preço ([Ofício-Circulado n.º 25131/2026](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/instrucoes_administrativas/Documents/Oficio-circulado-25131-2026.pdf), pontos 23 e 25). Quem a escreve escolhe a linha e a taxa que ela devia ter, com o motivo de isenção, se for caso disso. O programa calcula o resto, e ninguém escreve o valor à mão.

Corrige-se tudo o que ainda resta da linha. A partir daí, a linha tem a taxa nova, e é essa que as notas seguintes usam. Por exemplo, uma fatura de 1000 euros a 23% devia ser a 6%:

| | Base | IVA que resta |
|---|---|---|
| Fatura | 1000 | 230 a 23% |
| Nota de crédito só de IVA, de 170 euros | 1000 | 60 a 6% |
| Devolução de metade, com 30 euros de IVA | 500 | 30 a 6% |

Cada linha da nota guarda as duas taxas, a base, o IVA a cada uma delas e as notas que já existiam. Essa lista é que diz a ordem, porque dois documentos podem ter a mesma hora. As contas estão em `vat_to_correct`. A aplicação mostra-as no rascunho, e as tabelas voltam a fazê-las ao gravar.

Cada linha leva a diferença que faz no IVA da sua taxa, com dez casas. O IVA não se arredonda ao cêntimo. A nota arredonda o seu total como as outras, e não tem base que se possa mexer, por isso o que faltar fica para a base da nota de crédito seguinte. Se não restar mais nada à taxa antiga, sai todo o IVA que lá estava. Assim, o que resta de uma fatura corrigida pode sempre ser devolvido numa só nota. A nota, no total, tem de corrigir pelo menos um cêntimo.

**O que o ecrã terá de perguntar ou avisar** numa nota só de IVA, porque o programa não o consegue saber. Os prazos das outras notas estão no [contrato](contrato.md#anular-ou-corrigir):
- **Se o cliente soube da correção.** Sem prova disso, ou de que o imposto lhe foi devolvido, quem emite não pode recuperar o IVA (Código do IVA, artigo 78.º, n.º 5; ofício, pontos 11 a 15 e 23).
- **Se ainda está no prazo.** O IVA cobrado a mais recupera-se em quatro anos, se a taxa estava errada, ou em dois, se foi um engano a escrever a fatura (ofício, quadro do ponto 21 e ponto 27). O programa não recusa a nota depois disso ([dúvida 7.13](duvidas-at.md)).
- **Se um cliente com NIF é um consumidor final.** O programa só o reconhece quando não há NIF.
- **Se a taxa nova está certa.** O programa compara-a com a que conhece para a data da fatura, e pede confirmação se for outra ([validar sem emitir](#validar-sem-emitir)).

**Quem espera por quem.** Duas notas sobre a mesma fatura, em séries diferentes, não se cruzam na série. Por isso, quem corrige ou anula uma fatura, ou anula uma das suas notas, bloqueia primeiro essa fatura. A ordem é sempre a mesma: rascunho, fatura, série. Só depois disso se lê o que falta creditar.

**O que a pessoa viu.** O rascunho de uma nota mostra a fatura, o que já foi creditado e que notas existem, e isso entra na impressão digital. Se entretanto sair outra nota, ou se a fatura for anulada, a emissão é recusada e mostra-se tudo outra vez.

**O que se confere.** Antes de mostrar ou emitir a nota, conferem-se a fatura e as notas que dizem corrigi-la, porque é daí que sai o que falta creditar. Se alguma foi alterada, a empresa pára. Uma nota que alguém passe para outra fatura, diretamente na base de dados, só se encontra em `Checker::verify`. Procurá-la em cada emissão obrigava a ler a empresa inteira.

**Os cêntimos.** A base e o IVA guardam-se com até dez casas, e só o total de cada documento se arredonda. Mas como cada nota arredonda o seu, três notas de um terço da fatura podiam devolver um cêntimo a mais ou a menos. Por isso, o total de uma nota não sai só das suas linhas: é o que restava do total da fatura, menos o que lá tem de ficar. E o que tem de ficar é o que resta nas linhas, com o IVA, arredondado. A base da nota mexe-se o mínimo para dar esse total. O IVA, as quantidades e os preços não se mexem.

Três unidades a 10,01 euros, com IVA a 23%, dão 30,03 e 6,9069, com um total de 36,94. Devolvidas uma a uma:

| Nota | Base | IVA | Total | Fica do total |
|---|---|---|---|---|
| 1.ª | 10,0127 | 2,3023 | 12,32 | 24,62 |
| 2.ª | 10,0073 | 2,3023 | 12,31 | 12,31 |
| 3.ª | 10,01 | 2,3023 | 12,31 | 0 |

- **A conta está no motor**, em `settle`, em `motor/src/totals.rs`. A base de dados volta a fazê-la antes de gravar cada nota, e recusa a que der outra coisa. O total que fica tem o mesmo nome nos dois lados, `total_after`, e um teste compara-os em milhares de valores perto de meio cêntimo.
- **As notas que já saíram não mudam.** Se algumas forem anuladas, ou se houver muitas notas só de IVA, o que resta do total pode ficar a vários cêntimos do que resta nas linhas. Cada nota seguinte leva a sua parte dessa diferença, na proporção do que credita.
- **Não se deve levar a diferença toda na primeira nota**, embora pareça mais simples. Quando essa nota também fosse anulada, a diferença de cada vez somava-se. Repartida, não passa de um cêntimo por cada vez que se anula e volta a emitir, a dividir pela nota mais pequena.
- **Se o IVA não couber no total, a nota sai sem base e com o IVA que couber.** Nesse caso, o IVA das notas fica abaixo do da fatura. Em 540 mil faturas inventadas, com preços de 1 cêntimo a 200 euros, coube sempre. À procura dos piores casos, com centenas de notas anuladas ou de correções, chegaram a faltar 8 cêntimos ([dúvida 7.1](duvidas-at.md)). O código QR leva só o IVA, sem o campo da base, como no exemplo 6 das especificações técnicas da AT (5.6) e na regra 3 f). Esse exemplo é uma nota de débito. Numa nota de crédito fazemos o mesmo, por analogia.
- **Uma fatura está creditada por inteiro quando as linhas já não têm nada**: nenhuma unidade por devolver com valor, e menos de um décimo de cêntimo na fatura toda. Essa folga existe porque há preços que não acabam, como um terço. O total pode chegar a zero antes, com artigos de menos de um cêntimo, e as unidades que faltam ainda voltam, numa nota de 0,00 euros. Se não faltarem unidades, um resto de preço abaixo de meio cêntimo já não conta. A função é `is_credited_in_full`.
- **O que o programa mostra por creditar vem das linhas.** Se já não houver nada numa taxa, ela não aparece, mesmo que a soma das bases tenha ficado a menos de um cêntimo (`left_to_credit`).
- **`check_draft` avisa, e nunca impede:** quando a base de uma nota fica a dois cêntimos ou mais do valor das suas linhas (`base_moves`), e quando leva menos IVA do que faltava (`vat_does_not_fit`).
- **As linhas podem não somar a base.** Hora e meia e meia hora a 33,33 euros mostram 50,00 e 16,67, e a base é 66,66. O PDF diz que os totais são calculados com os valores exatos.
- **As linhas podem não somar o total da nota.** O PDF diz por palavras de quanto é o acerto, e se é a mais ou a menos. Se for menos de um cêntimo, não se vê, e não diz nada.
- **As notas de débito e as que só corrigem o IVA** somam as suas linhas, e nada nelas se mexe.

**Os documentos antigos ficam como estavam.** Antes, a base e o IVA de cada taxa arredondavam-se ao cêntimo. Esses documentos continuam certos, e a 2.ª via sai igual, com as mesmas frases. Cada documento novo leva gravado que é da regra nova (`exact_amounts`), e os antigos não têm lá nada. O programa não o deduz da data, da versão nem dos valores, porque um documento novo pode ter os mesmos valores que um antigo e uma página diferente. A marca entra no resumo do documento, por isso mudá-la dá erro na verificação, e a base de dados não aceita um documento novo sem ela. O que resta de uma fatura antiga credita-se pela regra nova, sobre o que lá está gravado.

## Uma fatura no lugar de outra

Quando a fatura tem o cliente errado e ele ficou com o original, não se pode anular. A AT aceita, **por agora**, uma nota de crédito com tudo e a seguir uma fatura nova ([Ofício-Circulado n.º 25131/2026](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/instrucoes_administrativas/Documents/Oficio-circulado-25131-2026.pdf), pontos 65 e 66). Vale até a Diretiva (UE) 2025/516 estar toda aplicada, e o ofício não diz quando. Está em `servidor/src/replace.rs`.

1. **Bloqueia** a fatura errada e, se já existir, a nota de crédito. Depois, as duas séries, sempre pela ordem do identificador. Duas pessoas que precisem das mesmas séries ao contrário não ficam à espera uma da outra.
2. **Faz os dois rascunhos** e verifica-os como quaisquer outros. As linhas da fatura nova são as da fatura errada, tal como lá estão: a unidade, a descrição, a menção da isenção e a data da venda não vêm das fichas de hoje. Levam as unidades que o cliente ainda tem, mesmo as que foram oferecidas, com o preço e o IVA que as notas lhes deixaram. As notas que só desfizeram a fatura não contam: é uma pessoa que diz quais são, e fica escrito na fatura nova (`replaces_undone_notes`). Se uma dessas notas dizia que voltaram unidades, confirma-se à parte que não voltaram. Ninguém envia as linhas.
3. **Compara** a fatura nova com o que resta nas linhas da errada, ao cêntimo, em cada taxa. Acima de dois cêntimos, recusa. Depois compara-a com a nota, que pode levar o que as anteriores arredondaram, e alguém confirma a diferença.
4. **Emite a nota e depois a fatura**, na mesma transação. Se a segunda falhar, a primeira nunca existiu, e nenhum número se gasta. Se uma das séries tiver um documento alterado, desfaz-se tudo antes de parar a empresa.

| O que a base de dados confere | De onde vem |
|---|---|
| A nota vem primeiro | Ofício, 65 |
| Não fica nada por creditar, mesmo que tenham sido várias notas | Leitura nossa do ofício, 65, que só fala de uma nota que anule a totalidade da fatura |
| A fatura nova diz qual corrige, e cada linha a data da venda | Ofício, 66 |
| Só muda o cliente: as linhas são as da fatura errada, sem o que foi devolvido, e o cliente não pode ser o mesmo | Regra nossa |
| Cada fatura só tem uma no lugar dela, que ainda conte | Regra nossa |
| A fatura errada não tem notas de débito sobre o preço, nem recibos, nem as notas dela os têm | Regra nossa, por agora |
| Enquanto a fatura nova contar, nenhuma nota da errada se anula. A nova conta com o que todas levaram | Regra nossa |
| Uma fatura substituída não leva mais notas. O que estiver errado corrige-se na nova | Regra nossa |

O motivo de isenção confere-se à data da primeira fatura da venda, que foi quando se escolheu, mesmo que esta já seja a terceira.

**Um pedido repetido tem de ser o mesmo.** Se os identificadores já serviram e o cliente, as séries, o motivo ou as notas que desfizeram a fatura são outros, é recusado. Senão, parecia feito o que ninguém fez.

**Não é uma venda nova.** A [proposta de uma linha](#o-preço-e-o-iva-habituais) conta com a data da primeira fatura, ou corrigir o cliente escondia um preço que mudou entretanto.

Cada substituição fica também em `audit_log`, como as anulações, com quem confirmou o quê.

## Anular uma fatura

Anula-se um documento que foi "invalidamente emitido". O original não pode ficar com o cliente, e uma 2.ª via tirada depois tem de dizer que está anulado ([perguntas frequentes da AT](https://info.portaldasfinancas.gov.pt/pt/apoio_contribuinte/questoes_frequentes/Pages/faqs-00082.aspx), 2764). O documento não muda e o número não volta a ser usado.

A mesma pergunta manda guardar o original no arquivo de quem o emitiu. O programa não guarda o PDF: quem o recuperar, em papel ou em ficheiro, é que o arquiva. Que ele não pode ficar com o cliente só o encontrámos aí. O Despacho n.º 8632/2014 não o diz, nem os artigos do Código do IVA sobre faturas e regularizações. O [Ofício-Circulado n.º 25131/2026](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/instrucoes_administrativas/Documents/Oficio-circulado-25131-2026.pdf) manda anular sem falar do original, e só nas faturas de tipografia quer todos os exemplares em arquivo.

1. **Bloqueia o documento**, e antes dele a fatura, se for uma nota. Quem quiser anular o mesmo espera. A hora lê-se depois disso.
2. **Confirma quem pede.** Só um administrador da empresa anula.
3. **Confere o documento.** Se foi alterado, a empresa pára e nada se anula. Se já estava anulado, devolve a anulação que existe, mesmo que o motivo agora seja outro. Se tiver notas ou recibos por anular, recusa. A lei só o diz das notas ([dúvida 5.12](duvidas-at.md)).
4. **Pede confirmação de que o original não ficou com o cliente**, se alguém o descarregou, e isso fica em `audit_log`. Se quem anula viu que ninguém o tinha e entretanto alguém o tirou, recusa, porque não lhe perguntaram por ele. Se ninguém o tirou, não exige nada, e o registo diz isso mesmo.
5. **Confirma que o motivo cabe no SAF-T:** entre 1 e 50 caracteres, e não só espaços.
6. **Se o relógio estiver atrasado, pede confirmação** de que a hora está certa, que também fica em `audit_log`. Vem depois do que a pessoa tem de corrigir, para ninguém confirmar e ser recusado a seguir.
7. **Grava** a anulação e o seu registo em `audit_log`, na mesma transação, através de uma função da base de dados.

`Issuer::issue` devolve sempre o documento juntamente com a anulação, se houver. Assim, quem voltar a pedir uma fatura anulada fica a saber.

**Se o original já saiu, dizem-no só duas funções:** `is_document_printed` e `is_receipt_printed`. Quem imprime, mostra ou anula pergunta-lhes, e o registo da anulação também. Uma maneira nova de o original sair muda essas duas, e mais nada.

**O que o registo do original não garante:**

- **Depois de repor uma cópia, conta-se que todos os originais já saíram.** O que se registou depois dela perdeu-se, por isso o `use-restored-copy` marca-os: o PDF seguinte é uma 2.ª via, e ao anular pergunta-se sempre pelo original. Se afinal nunca tinha saído, o cliente também não o tem, e a pessoa pode confirmá-lo.
- **Nas anulações anteriores à migração `0024_cancelled_original.sql`, a confirmação pode ser falsa.** O registo dizia sempre que o cliente não tinha o original, mesmo que ninguém o tivesse descarregado. Essas linhas não mudam, porque `audit_log` não se altera. Para saber se havia original, procura-se `printed the original` do mesmo documento, ou `printed the original receipt` do mesmo recibo. Antes da `0021_receipt_originals.sql`, os recibos não tinham PDF, por isso nenhum tinha original.
- **Não distingue "nunca lhe chegou" de "devolveu".** Nos dois casos diz só que o cliente não tem o original.

## Passar um recibo

Um recibo (`RG`) diz quanto se recebeu de uma ou mais faturas e notas de débito do mesmo cliente, por que meios e quanto o cliente reteve de imposto. O que se recebeu mais o que ele reteve é o que fica liquidado: uma fatura de 1230 euros com 230 de retenção fica paga com 1000. A retenção é feita ao pagar, e não ao emitir a fatura ([CIRS](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/cirs_rep/Pages/irs101.aspx), artigo 101.º, n.º 8). O programa regista o valor, mas não calcula a taxa.

1. **Bloqueia os documentos que vai liquidar**, primeiro as faturas e depois as notas de débito, e só então a série. O que falta de uma nota de débito também depende da fatura que ela corrige, por isso bloqueia-se essa também. Quem quiser corrigi-los, anulá-los ou receber deles espera. Anular uma nota de débito bloqueia a fatura antes da nota, e por isso a ordem tem de ser esta.
2. **Vê se já existe um recibo com esse identificador.** Com o mesmo conteúdo, devolve-o, mesmo noutro dia. Com outro, recusa. Quem pede escolhe o identificador, por isso repetir um pedido nunca dá dois recibos.
3. **Confere os documentos, as suas notas, os outros recibos que os liquidam e o último da série.** O que falta receber vem daí. Se algum foi alterado, a empresa pára.
4. **Diz tudo o que está errado** de uma vez, com a linha e o campo. Nunca se recebe mais do que falta. Os pagamentos têm de dar a soma do que se recebeu de cada documento, e nenhum pagamento pode ter uma data que ainda não chegou, mesmo que alguém confirme um recibo com data futura. A consumidor final, cada recibo é de um só documento.
5. **Pede confirmação** se a data for futura, se o relógio estiver atrasado ou se já houver um recibo igual: o mesmo documento, o mesmo valor recebido e o mesmo dia de pagamento. O que o cliente reteve não conta, porque com e sem retenção pode ser o mesmo dinheiro. Numa linha em que nada entrou, comparam-se o retido e a data do recibo.
6. **Pede a assinatura**, como numa fatura, e confere-a com a chave pública. Cobre a data, a hora, o número, o total sem descontar a retenção e a assinatura do recibo anterior da mesma série. O Despacho (1.1) ainda isenta os recibos, mas a AT respondeu que seguem as mesmas regras ([dúvida 5.6](duvidas-at.md)).
7. **Grava** o recibo e o seu registo em `audit_log`, na mesma transação do número e da assinatura. A base de dados volta a conferir as somas, o cliente e o que falta.

Uma nota de crédito pode vir depois de a fatura estar paga. Emite-se na mesma, e a diferença aparece como valor a devolver.

**Quando uma nota de débito corrigiu a taxa de IVA, é preciso escolher a quem conta cada nota de crédito.** A nota de crédito só diz que fatura corrige, mas também leva o IVA que a de débito acrescentou. A lei não o resolve, e a escolha é nossa:

- **Uma nota de crédito nunca conta para uma correção que veio depois dela.** Cada correção guarda que notas vieram antes, por isso a ordem não depende do relógio.
- **As outras** contam primeiro para o que ainda falta receber das correções, da última para a primeira, e depois para a fatura. O que sobrar é para devolver, e aparece na fatura.

O programa não sabe o que já foi devolvido. Por isso, uma fatura pode mostrar um valor a devolver, de antes da correção, enquanto a correção ainda está por receber. Uma nota de débito que não corrige o IVA é sempre uma dívida à parte.

O recibo copia os dados do cliente da fatura mais recente que liquida, e dá sempre preferência a uma que já tenha o NIF. Uma nota de débito conta como a fatura que corrige, porque só repete os dados dela, que podem ser antigos. Só o código QR os pode recusar. Uma fatura antiga com um NIF que hoje já não se aceita continua a poder dar-se como recebida, porque o dinheiro entrou.

Anular um recibo segue as mesmas regras de uma fatura, e o que ele liquidou volta a faltar.

### Verificar sem emitir

`Issuer::check_receipt` diz o que está errado num recibo, o que é preciso confirmar, a data que teria e os totais. Não grava nada, não bloqueia ninguém, e quem só lê também pode perguntar.

- **Usa as mesmas regras da emissão** (`examine`), por isso o que passa aqui é emitido, se nada mudar entretanto. Quase todos os testes que emitem um recibo perguntam antes e comparam as duas respostas.
- **Lê tudo do mesmo instante.** Se alguém emitir outro recibo a meio, metade da resposta de antes e metade de depois parecia uma alteração na base de dados, e parava a empresa sem razão.
- **Um recibo que já existe** dá sempre `AlreadyIssued`, mesmo com outro conteúdo.
- **Para emitir é preciso o que a pessoa viu.** A verificação devolve uma impressão digital do que faltava receber em cada documento e dos recibos e notas que contam para isso, um a um. A emissão bloqueia os documentos, compara-a, e recusa com `Changed` se for outra. Sem isto, duas pessoas podiam registar o mesmo dinheiro com valores diferentes, desde que os dois coubessem. Os recibos vão um a um para quando se anula um e se passa outro igual: o que falta fica na mesma, e a hora também pode ficar, se o relógio esteve adiantado. Pedir outra vez um recibo que já saiu não a compara.
- **Para emitir é preciso a data que a pessoa viu.** Sem data, a verificação diz a de hoje. A emissão recusa: a meia-noite pode ter passado entretanto, e o recibo sairia com um dia que ninguém viu, até noutro ano.

### Ver os recibos e o que falta receber

- **`Issuer::receipt`** lê um recibo e confere-o. Se foi alterado, não o mostra, e a empresa pára. Os outros continuam a ver-se.
- **`Issuer::list_receipts`** lista-os do mais recente para o mais antigo, incluindo os anulados, que dizem que o são. Pode ser só os de um cliente ou os que liquidam um documento, e nesse caso diz também quanto desse documento cada recibo liquidou.
- **`Issuer::list_outstanding`** lista o que falta receber ou, em separado, o que há a devolver, do mais antigo para o mais recente. A página seguinte continua no mesmo sítio, mesmo que a última fatura tenha sido paga entretanto. Uma fatura em IVA de caixa também aparece, embora ainda não se possa receber. **Falta receber quer dizer que não há recibo:** o programa não sabe do dinheiro que entrou sem se ter passado um.

Calcular `document_balance` para cada fatura demorava segundos numa empresa grande. Por isso, a lista escolhe primeiro com uma só conta para a empresa toda, e só calcula ao pormenor as que mostra e as que têm o IVA corrigido por uma nota de débito. O teste `the_list_says_the_same_as_each_document` compara as duas contas.

O que falta numa fatura com o IVA corrigido depende das notas de débito dela, e o contrário também. `balances_together` faz a conta de todas de uma vez, e `document_balance` tira de lá a do documento que se pede. Quem precisa de várias da mesma fatura, como as listas, pede-as juntas: uma de cada vez, cada uma volta a ler todas as notas, e uma fatura com 500 demorava mais de dois minutos. O teste `an_invoice_with_many_notes_is_read_once` conta o que se lê.

**Cada retenção diz de que documento é** (`receipt_withholdings.document_id`), porque isso já não se pode acrescentar depois de emitido. A linha guarda o que se liquida, com o retido, e o que entrou é a diferença. Um documento pode ter várias retenções, de leis diferentes. A base de dados recusa uma de um documento que não está no recibo, ou que passe o que ele liquida. **O código da verba do imposto do selo só o programa o confere:** quem emitir por SQL direto consegue pôr lá outro texto, com até 60 caracteres. A `0028_withheld_lines.sql` recusa uma base de dados que já tenha retenções sem isto: só as pode haver em formação, e o resumo do recibo não deixa acrescentar nada. `open-fatura migrate` diz então o que fazer. Os recibos sem retenção ficam com o mesmo resumo, e uma base de dados que só tenha desses atualiza-se.

**Por agora**, não há recibos no regime de IVA de caixa. Um desconto dado no pagamento, ou uns cêntimos que faltem, só se resolvem com uma nota de crédito.

**O papel de um recibo** diz que não serve de fatura (Despacho, 1.2), que documentos se pagaram e quanto de cada um neste recibo, que pode ser só uma parte. Se houver retenção, a coluna chama-se "Liquidado neste recibo", porque nem tudo se pagou. Depois do total, e sem o mudar, vem o que o cliente reteve, com um nome que ninguém altera (2.2.7), e quanto entrou. Cada meio de pagamento, com o seu dia, vai à parte: se forem tantos que não caibam na página do total, vêm antes dele, porque o total só pode estar na última (2.2.11). Os valores retidos em cada fatura não vão ao lado dela, porque ficavam antes do total. Vão por baixo da soma, só quando há mais do que uma fatura ou do que uma lei. A lei em que a retenção se apoia é a pessoa quem a escreve, e vai à parte, sem valores, porque pode ficar antes do total. No imposto do selo é o código da verba, e o papel escreve "verba 22.2". Se forem várias do mesmo imposto, cada uma tem um número, que liga o texto aos valores. Só vão até três valores, contando outra vez a fatura que tenha outra lei: medido a 29 de dezembro de 2026, com os números, os valores, o nome e a morada mais compridos que o programa aceita, três cabem sempre na página do total e quatro nem sempre, e o total só pode estar na última (2.2.11). Com mais, vão só as somas e uma frase, que diz que se pode pedir o resto a quem o emitiu, porque quem o recebe não tem o programa. **É assim também quando coubessem.** O texto depende só do que está no recibo, e nunca de quem imprime nem do registo. Assim, a 2.ª via tem sempre o conteúdo do original (2.2.15), mesmo numa cópia reposta ou com outro programa a imprimir. Isto é escolha nossa: a lei não fala em separar a retenção por fatura. Se ficou tudo retido, o papel diz que se receberam 0,00 €. Quem dispensa a retenção tem lá a frase que a lei manda escrever (Código do IRS, artigo 101.º-B, n.º 2). O resto é como nas faturas: só a primeira impressão é o original, e as outras dizem que não são.

## Encontrar alterações

A assinatura da AT cobre a data, a hora, o número, o total e a assinatura anterior. Não cobre, por exemplo, o nome do cliente ou as linhas. Por isso, cada documento guarda também um resumo SHA-256 de todo o seu conteúdo, incluindo a empresa e a série a que pertence.

- **Ao emitir**, confere-se só o último documento da série. Uma nota confere também a fatura e as notas que dizem corrigi-la. Anular uma fatura ou uma nota confere as mesmas.
- **Ao pedir outra vez uma fatura já emitida**, confere-se essa fatura, porque pode ser para imprimir.
- **`Checker::verify`** confere tudo o que a empresa emitiu e anulou:
  - cada documento e cada recibo, a cadeia de assinaturas de cada série e as anulações;
  - que cada série tem tantos documentos como o seu último número, a hora do último, e o código da AT e o regime de IVA que eles levam;
  - que tudo o que `audit_log` diz que foi emitido, e cada série que diz que foi criada, está nas tabelas e só uma vez;
  - que as substituições de `audit_log` são as das faturas;
  - que a folha de cada um é a que foi emitida, e que nenhuma ficou sem documento;
  - que nenhuma linha ficou sem documento, nenhuma nota sem fatura e nenhum documento sem série;
  - que na base de dados não há nada de outra empresa.
- **`Checker::verify_all`** faz isso às empresas da base de dados. Um erro numa não impede a verificação das outras, e uma base com documentos e sem a empresa deles deixa de abrir. Tem de correr quando a aplicação arranca e uma vez por dia. Usa uma conta própria, com ligações que os pedidos de fora não alcançam. Quem a chama é o [programa que responde aos ecrãs](servidor-http.md#sem-ninguém-pedir). Exportar o SAF-T também confere tudo, com a sessão de quem exporta, menos as linhas de outra empresa e [o que depende de `signing_keys`](#uma-chave-trocada-ou-um-documento-alterado), que essa conta não lê.
- **Cada problema fica em `integrity_failures`**, com o documento ou a série a que diz respeito, para quem aloja saber onde olhar. A verificação diz o primeiro de cada série, e continua nas outras.
- **Nem todos os erros param uma empresa** (`comes_from_the_tables`, em `integrity.rs`). Um valor que o programa nunca escreve e que as tabelas recusam só pode vir de uma alteração, ou de um disco estragado: a empresa pára, e o resto confere-se na mesma. Uma ligação que cai, uma máquina sem memória ou uma conta sem direitos não dizem nada sobre os documentos: a verificação dá erro e repete-se.
- **Um programa desatualizado também não pára ninguém.** O resumo de um documento conta com todos os campos, e quem não conhece um deles faz outro. A última migração deixa o seu número escrito em `tables_version`, e `is_newer` compara-o com o do programa. É uma função sem direitos a mais, que qualquer conta lê. `is_migrated` usa o mesmo número para saber se as tabelas são antigas. Pergunta-se ao abrir a empresa, em cada verificação diária, antes de qualquer mudança que alguém faça numa empresa, também às pessoas e aos dados dela, antes de imprimir e de exportar o SAF-T, e em `stop`, que é por onde passam todas as paragens. Se a pergunta falhar, ou demorar mais de dois segundos, `stop` grava a paragem na mesma. O mesmo acontece numa transação que só veja a base como estava antes de a atualizarem. Entrar, sair e mudar a própria palavra-passe não perguntam: são de uma pessoa, e ninguém pode ficar sem conseguir sair.
- **Os documentos leem-se um a um.** Cada consulta pede até mil, mas o programa só tem um em memória, e o Postgres só faz os seguintes à medida que são lidos (`servidor/src/rows.rs`). Assim, a memória é a do maior documento, e não a de todos juntos. Os outros pedidos têm a sua vez entre dois documentos longos, ou ao fim de um milissegundo de documentos pequenos. O mesmo vale para os recibos, e para o que se confere antes de uma nota ou de um recibo.

Uma anulação também guarda um resumo do seu conteúdo, que inclui a empresa e o documento. O mesmo resumo fica em `audit_log`. Sem isso, bastava apagar uma linha para uma fatura anulada parecer válida. Assim, a verificação encontra uma anulação apagada, mudada, passada para outro documento ou inventada. A aplicação não consegue escrever esse registo sem anular.

Com os recibos é igual: cada um é assinado com o anterior da mesma série, e o resumo de cada um, e o de cada anulação, ficam também em `audit_log`. A verificação confere as assinaturas e ainda que não falta nenhum na série, que cada um está certo nas suas contas e que nenhum documento recebeu mais do que o seu total. As notas de crédito não entram nessa conta, porque uma devolução depois de paga não é um erro.

O resumo não tem segredo, e por isso protege menos do que a assinatura: o que ela cobre, ninguém o muda sem a chave. O que falta está em [O que isto não resolve](#o-que-isto-não-resolve).

Para voltar a emitir depois de uma falha, é preciso repor o documento original a partir de uma cópia e fechar a falha com o relatório técnico. Se só se fechar a falha, a verificação seguinte volta a parar a empresa.

**Lê o relatório antes de fechar**, porque depois já não se emenda. Não ponhas nele dados de clientes. Escolhe primeiro a empresa, com `set open_fatura.company_id = '<identificador>'`: sem isso, o Postgres responde `UPDATE 0` e a falha continua aberta. Se te enganaste:

- **no texto ou na data**, junta outra linha à tabela, já fechada, com o certo;
- **na falha**, já não a podes reabrir. Pede a quem lá trabalha que não emita, e volta a arrancar o `serve`, que confere todos os documentos e pára outra vez a empresa se a diferença ainda existir. A conferência acabou quando os registos disserem `checked the documents of` e quantas empresas foram. Se antes disserem `wasn't checked`, `weren't checked` ou que uma base de dados não se pode usar, ou se o número não chegar a todas as empresas, [ainda não prova nada](servidor-http.md#sem-ninguém-pedir).

### Uma chave trocada ou um documento alterado

Nos dois casos, a assinatura não bate certo com o documento. Mas uma chave trocada é um engano na configuração, que não pode parar ninguém, e um documento alterado tem de parar a sua empresa, e só essa. O resumo do conteúdo não depende da chave, por isso uma alteração que não o refaça vê-se sempre. Nas outras, decide a assinatura (`Keys`, em `integrity.rs`):

| O que se encontra | O que se conclui |
|---|---|
| A chave dessa versão fez a assinatura, mas para outros dados | O documento foi alterado |
| Outra chave, que já deu provas, fez a assinatura | A versão da chave foi alterada |
| A chave dessa versão não está na configuração, e o número também não está em `signing_keys`, nem sequer sem chave. Nunca assinou nada | O documento foi alterado. Quem pára a empresa é a verificação que corre ao arrancar e todos os dias. Até lá, o documento não se mostra nem se exporta |
| Nenhuma chave a fez, e a dessa versão já deu provas noutro documento | A assinatura foi alterada |
| Nenhuma chave a fez, e a dessa versão ainda não deu provas. Só numa instalação antiga | Não se sabe. A empresa não abre, ou deixa de abrir no fim da verificação diária, até alguém [confirmar a chave](servidor-http.md#arrancar-e-parar). Não fica marcada como parada, mas o documento não se mostra nem se emite a seguir a ele |

**Um número de versão é de uma só chave, para sempre.** As empresas usam as mesmas chaves, e cada base de dados compara-se com a mesma pasta em `OPEN_FATURA_KEYS`: a que tiver outra chave numa versão não abre. Se nessa base houver um documento assinado com a outra chave, e nenhuma empresa confirmar a que está na pasta, também não abrem as que ainda a podiam estrear, para não ficar com o número de outra. Sem esse documento, é só uma linha que alguém escreveu, e fecha apenas a empresa dela. Ainda pode acontecer em dois casos, e não se desfaz: se as bases que a desmentem não se conseguirem ler, ou entre duas procuras, que são de minuto a minuto. Se uma chave nova ficasse com o número de uma antiga, os documentos da antiga passavam a parecer alterados. Isto é uma conclusão nossa: o [Despacho n.º 8632/2014](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Despacho_n%C2%BA_8632_2014_03_07.pdf) só pede que as versões sejam números inteiros seguidos (2.1.3) e que o produtor comunique a mudança (2.1.4). Por isso, a base de dados guarda em `signing_keys` que chave é cada versão:

- **O primeiro documento de uma versão regista a chave**, na mesma transação, dentro de `issue_document` ou de `issue_receipt`. Uma chave nova pode aparecer primeiro num recibo. A aplicação não tem outra maneira de lá escrever, nem lê a tabela. Se já lá estiver outra chave, o documento não se grava, não se gasta o número e a emissão responde `KeyReused`. O programa de assinatura só diz a versão com a assinatura, por isso confere-se depois de assinar e antes de gravar. Essa assinatura não sai da memória.
- **Dois primeiros documentos ao mesmo tempo** não se bloqueiam. O registo é o último passo que pode esperar, e espera só que o outro acabe de gravar. Depois disso, ninguém volta a esperar.
- **Ninguém muda nem apaga uma linha**, nem a dona das tabelas.
- **Numa instalação que já tinha documentos**, a migração só sabe os números das versões. Uma versão fica sem chave até um documento provar qual é, ao arrancar ou na verificação diária (`prove_key`). Até lá não serve para emitir em nenhuma empresa, e a resposta é `KeyNotProved`. É o que acontece se o único documento que a provava tiver sido alterado. Enquanto só houver dados inventados, a saída é guardar essa base e começar outra.
- **Se duas chaves já tiveram o mesmo número antes de esta tabela existir**, fica registada a primeira que se provar, e as empresas com documentos da outra param na verificação seguinte, mesmo que ninguém os tenha alterado. Os dois documentos dizem a mesma versão, por isso não há maneira de os distinguir. Só pode ter acontecido em experiências, porque nenhuma versão emitiu ainda documentos a sério: começa outra base de dados.
- **Uma cópia de segurança reposta não conhece as versões usadas depois dela.** Os números continuam gastos, porque os documentos que assinaram já podem ter saído. Repõe a base de dados, mas nunca a pasta das chaves por uma mais antiga, e dá à chave nova o número a seguir ao maior que alguma vez usaste.
- **A pasta das chaves é que manda.** A cópia na base de dados serve para comparar e para a [recuperar](servidor-http.md#recuperar-as-chaves-públicas), e nunca chega para dar um documento por bom: quem alterasse os documentos na base de dados podia trocar lá também a chave.

Uma chave dá provas quando é a que está registada ou, se ainda não houver nenhuma, quando fez a assinatura de um documento, de qualquer empresa, que diz ser da versão dela. Com RSA, a chave pública chega para saber se uma assinatura foi feita pelo seu par, mesmo sem saber para quê (`PublicKey::made`, no motor).

Só a última linha deixa dúvidas, e só enquanto a versão estiver em `signing_keys` sem chave. É preciso que alguém tenha inventado uma assinatura, refeito o resumo, e que nenhum outro documento use essa chave. O documento seguinte da série tira a dúvida, porque a assinatura dele cobre a anterior.

`Checker::wrong_keys` corre ao arrancar e no fim de cada verificação diária. Se faltar uma chave registada, ou se for outra, essa empresa não abre, ou deixa de abrir, e as outras continuam. O programa só não arranca se nenhuma abrir. Se todas tiverem chave, não lê nenhum documento.

Para as que não têm, procura a prova no primeiro e no último documento de cada série, para não atrasar quem está à espera: com 1000 empresas e 10 mil séries, demora 0,9 s na máquina das [medições](#medições). Se não a encontrar, a empresa não abre. Uma chave antiga que só apareça a meio das séries encontra-se na verificação de todos os documentos, que também não pára ninguém por isso.

### Uma cópia reposta

A tabela `this_database` tem uma só linha, com o que só esta base pode dizer de si. Se não bater certo, é uma cópia: um trigger recusa documentos, anulações, recibos e sessões, e as sessões que vieram nela não valem. É a base de dados que o faz, por isso uma ligação que já estivesse aberta também não passa.

| Guarda | Deixa de bater certo quando |
|---|---|
| Que transação gravou a linha | A linha foi gravada outra vez, que é o que faz o `pg_restore`, mesmo só com as linhas |
| O identificador da base de dados | Foi criada a partir de outra, com `template` |
| O identificador da tabela | As tabelas foram criadas outra vez |
| A linha de tempo do Postgres | Alguém recuperou os ficheiros do servidor inteiro, ou promoveu uma réplica |

- **Arrumar a tabela** (`vacuum full`, `cluster`, `reindex`) ou mudar o nome à base não conta.
- **Depois do `pg_upgrade`, a linha de tempo recomeça em 1.** Aceita-se, porque uma recuperação só a faz subir, e o `serve` toma nota ao abrir a empresa.
- **Quem grava a linha é a função que cria a empresa.** Se fosse um trigger, bastava repor as linhas em tabelas novas para tudo parecer certo.
- **Uma migração que regrave esta tabela fecha todas as empresas.**
- **Para ler, confere-se uma vez por transação se a base é uma cópia**, porque cada tabela pergunta quem está a trabalhar e a resposta não muda a meio. **Para gravar um documento, uma ficha, um rascunho, um convite ou uma sessão nova, confere-se sempre** (`0027_ask_once.sql`).
- **Os triggers também podem faltar numa cópia.** Por isso, o comando compara tabelas, regras, triggers, políticas e funções com os de uma base vazia, feita na altura.

O que se faz a seguir está em [servidor-http.md](servidor-http.md#repor-uma-cópia), e a função em `servidor/src/restored.rs`.

### Recuperar uma fatura que a cópia perdeu

Uma fatura emitida depois da última cópia não está na base reposta, mas o cliente tem-na. O [Despacho n.º 8632/2014](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Despacho_n%C2%BA_8632_2014_03_07.pdf) manda voltar a pô-la a partir do duplicado, como um documento novo (2.5). Faz-se com `Issuer::recover` (`servidor/src/recover.rs`). **Ainda não há ecrã nem PDF para isto.**

Um administrador escreve um rascunho igual ao papel, com a data dele, e à parte o que o papel diz: NIF de quem emitiu e do cliente, número, ATCUD, se tem IVA de caixa, IVA e total. O programa compara as duas coisas antes de assinar. Em formação, o NIF de quem emitiu é o do produtor do programa.

| Regra | Quem a impõe |
|---|---|
| Só um administrador, e só depois de repor uma cópia | A base |
| Numa série só para isso, por tipo e por ano (2.5.2). O que a série recupera nunca muda | A base |
| Do mesmo tipo (2.5.3), e com o ATCUD do número que tem | A base |
| No mesmo regime de IVA que o papel diz. A base também o compara, se a cópia conhecer a série | O programa e a base |
| Só de uma série que a reposição fechou, e nunca um número que a cópia ainda tem | A base |
| Só um que conte por cada original (3.2.2), pelo número e pelo ATCUD. Se for anulado, pode recuperar-se outra vez | A base |
| Ninguém volta a criar uma série com o código de uma fatura recuperada, ou o mesmo número saía outra vez | A base |
| Dos mesmos NIF, com os totais do papel e o número escrito como a cópia o escreve | O programa |
| De uma série que a cópia não conhece, só se a pessoa disser que é nova. Fica no registo | O programa |

- **Leituras nossas da lei.** O ano da série é o da data do original, porque o Despacho só diz "específica anual". A data não pode ser anterior ao último documento que a cópia tem da mesma série. A hora da gravação nunca anda para trás, nem com confirmação, embora o 3.4.3 só peça uma: aqui as datas não dizem a ordem.
- **A data pode andar para trás**, porque é a do original (2.5.6) e as faturas aparecem por qualquer ordem. Uma data posterior à reposição pede confirmação: a fatura pode ter sido emitida com data futura (3.4.2).
- **A tabela guarda os dois números.** Lá dentro, uma nota refere o novo, porque as regras das notas o comparam. No SAF-T sai sempre o do original, que é o que o cliente conhece (2.5.7).
- **Os documentos que nunca se perderam não mudam**, nem o resumo deles.
- **Se as contas derem outro total, vale o papel** (3.3.2). Quem recupera escreve a base e o IVA de cada taxa, como lá estão, e são esses que ficam na fatura, no SAF-T e no código QR. As duas contas vão para o registo, com quem o fez. Acontece sem enganos: até às casas decimais, o programa arredondava de outra maneira.
- **Só os totais vêm do papel.** O valor de cada linha continua a ser o das contas de hoje. Por isso, se a base ou o IVA de uma taxa diferirem mais de dois cêntimos, recusa-se: o arredondamento não explica tanto, e falta uma linha ou há um preço mal copiado.
- **Se as taxas escritas não somarem o total, recusa-se.** O papel mostra cada valor ao cêntimo, por isso pode não somar. Mas com as linhas certas as contas dão o mesmo, e ninguém tem de escrever as taxas. O engano está nas linhas.
- **Uma venda recuperada conta na data dela.** Não muda o preço que se propõe a seguir, nem a morada do cliente no SAF-T.
- **Quem recupera e quem cria uma série esperam uns pelos outros**, na mesma empresa (`lock_recovered`).

**O que ainda falta:**

- **Não sai PDF** de uma fatura recuperada, nem de uma nota, de uma fatura substituta ou de um recibo sobre ela. A primeira tem de dizer "Cópia do documento original" (2.2.10), e as outras o número do original. O que sair no original já não muda, por isso não sai nada até isso existir. Antes disso, o documento tem de guardar se os totais vieram do papel: hoje diz sempre que os valores são exatos (`exact_amounts`).
- **Só faturas.** Notas e recibos ainda não. Por isso, uma fatura recuperada pode já ter tido uma nota de crédito que se perdeu, e o programa não o sabe.
- **Uma fatura que tinha substituído outra** recupera-se sem dizer qual.
- **Não avisa de que a venda pode contar duas vezes.** Acontece se alguém já a emitiu outra vez como uma fatura normal, ou se a série e o ATCUD foram os dois mal copiados e a cópia não os conhece. Antes do ecrã, tem de pedir confirmação quando já houver uma fatura do mesmo cliente, com a mesma data e o mesmo total.
- **Ao anular uma recuperada, não pergunta porquê.** Pode ter sido um engano ao recuperar, e o cliente fica com o papel, ou a fatura pode deixar de valer, e então o papel tem de voltar. O registo só diz que o cliente o tem. Se entretanto se repôs outra cópia, só se consegue anular dizendo que o papel voltou, mesmo que não seja verdade.
- **Uma cópia mais antiga esquece o que já se recuperou**, como esquece o resto. O papel de uma recuperada diz qual é o original, e é esse que se volta a recuperar.
- **O mês pode já estar entregue.** O SAF-T de um período muda quando se recupera uma fatura dele, e nada avisa. Não sabemos se conta duas vezes no e-Fatura ([4.11](duvidas-at.md)).
- **Se alguém criou uma série com o código de uma que se perdeu**, as faturas dessa já não se recuperam.

## Rever as taxas, uma vez por ano

`vat_rates_to_review` diz o ano cujas taxas ninguém reviu ainda, se alguma ficha de artigo de antes de ele começar tiver a taxa reduzida, a intermédia ou a normal. Uma empresa parada não o vê. É só para o [aviso de janeiro](contrato.md#rever-as-taxas-de-iva-uma-vez-por-ano).

- **Quem reviu fica em `audit_log`**, com o ano, e uma só vez por ano. A base de dados só aceita essa linha de um administrador.
- **`products.added_at` não é a data de criação dos artigos antigos.** Ninguém guardou essa data. Os que já existiam quando a migração 0045 correu têm o dia da atualização ou, se for depois, o fim de 2026. Assim, a primeira pergunta é sempre sobre 2027 ou depois. **Nesses, a data é a de um dia em que não aconteceu nada.** Por isso, só esta função a pode ler: nenhum ecrã, ficheiro ou documento a mostra, e um teste falha se mais alguma coisa a usar.
- **Uma ficha sem taxa escrita não conta**, mesmo que o artigo já se tenha vendido. Nesse caso, a proposta vem da [última venda](#o-preço-e-o-iva-habituais), que também pode ter a taxa antiga.
- **Repor uma cópia de segurança** de antes da resposta faz a pergunta voltar.

## Exportar o SAF-T

`Issuer::export_saft` escreve o ficheiro de um ano ou de um mês completo ([Portaria n.º 302/2016](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Portaria_302_2016.pdf), anexo I, 1, alíneas c) e i)). Só exporta um administrador da empresa ou quem tem o papel de só ler, e só escolhe o período: não pode deixar de fora séries nem tipos de documento (Despacho, 2.6.4 e 3.3.1).

1. **Tira uma fotografia.** Tudo o que se segue lê a base de dados tal como estava nesse instante, mesmo que alguém emita ou anule entretanto.
2. **Confere a empresa inteira**, como `Checker::verify`, e não só o período. Se alguma coisa foi alterada, a empresa pára e não há ficheiro. Também não há se uma chave não estiver na configuração, ou se o período não tiver documentos nem recibos: um ficheiro vazio podia passar pelo que a AT pede a quem não faturou, que se diz de outra maneira ([Decreto-Lei n.º 198/2012](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto-Lei%20n%20_198_2012_24_08.pdf), artigo 3.º, n.º 9).
3. **Escreve ao lado**, num ficheiro que acaba em `.partial` e que só o dono consegue ler. Passa duas vezes pelos documentos e pelos recibos, porque os totais vêm antes deles, e nunca tem mais de um em memória.
4. **Regista a exportação** em `audit_log`: quem, que período, quantos documentos e quantos recibos.
5. **Dá o nome final ao ficheiro.** Se alguma coisa falhar antes, o `.partial` é apagado. Se o programa morrer, fica, mas nunca com o nome de um ficheiro completo.

**O que uma versão emitiu, as seguintes têm sempre de conseguir calcular outra vez.** O ficheiro leva os valores de cada linha, que não ficam guardados: o motor volta a fazê-los. Se um só deixasse de caber nos 28 algarismos, a empresa ficava sem o SAF-T de todo o período. Uma conta do motor pode por isso passar a aceitar mais, mas nunca menos. Um teste, `what_was_issued_can_always_be_worked_out_again`, tem linhas feitas para esse limite, e nenhuma se tira.

**O que lá vai**
- Todos os documentos com data no período. Os anulados também, com o estado `A`: contam no número de documentos, mas não nos totais (4.1.1 a 4.1.3). Um documento anulado depois de exportado aparece como anulado na exportação seguinte ([perguntas frequentes da AT](https://info.portaldasfinancas.gov.pt/pt/apoio_contribuinte/questoes_frequentes/Pages/faqs-00082.aspx), 2763).
- Os recibos com data no período, na tabela `Payments` (4.4), anulados também. O valor é o que ficou pago, com o que o cliente reteve: 1000 € recebidos e 230 € retidos dão 1230 € (4.4.4.15.3). As retenções do mesmo imposto e da mesma lei vão somadas, porque o ficheiro não tem onde dizer de que fatura são (4.4.4.16). O imposto vai a zero, porque o recibo não o separa (2794 e [dúvida 5.7](duvidas-at.md)). Um mês pode só ter recibos, de faturas de meses anteriores.
- **Em cada fatura, como foi paga** (`Payment`), pelos recibos que contam, mesmo os de depois do período: a AT pede o pagamento sempre que o programa o saiba, e só então (2783). O que o cliente reteve fica só no recibo ([dúvida 5.17](duvidas-at.md)). Por isso, o mesmo mês exportado mais tarde pode dizer mais. Se um recibo tiver várias faturas e o dinheiro tiver chegado de mais do que uma maneira, ninguém sabe que parte foi de cada uma, e a fatura não diz nada ([dúvida 5.16](duvidas-at.md)). Com retenção, a fatura diz só o que entrou dela. É leitura nossa, apoiada na 2783, que fala da "receção de um meio de pagamento": o que o cliente reteve não se recebeu. Se ele reteve tudo o que esse recibo liquidou dela, não diz nada. Quanto se reteve de cada fatura não vai em lado nenhum do ficheiro: a retenção é do recibo todo (4.4.4.16), e é lá que vão sempre os meios e o que se reteve. Por isso, o que falta receber não se lê nas faturas, e quem somar as duas tabelas conta o mesmo dinheiro duas vezes.
- Só os clientes, artigos e taxas que aparecem nesses documentos e recibos (2747). Levam os dados que lá estão, e não os das fichas de hoje. Isto é leitura nossa: a Portaria e a mesma pergunta falam das fichas, a que se junta o que só está nos documentos ([dúvida 6.8](duvidas-at.md)).
- **Um registo por cliente com NIF.** A Portaria não deixa haver dois com o mesmo `CustomerID` (2.2.1). É leitura nossa ([dúvida 6.8](duvidas-at.md)) que o nome e a morada são os da fatura mais recente, entre as do período, as que as notas dele corrigem e as que os recibos dele liquidam. Uma fatura anulada só conta se não houver outra, porque pode ter sido anulada por causa desses dados. O mesmo para uma que tem [outra no lugar dela](#uma-fatura-no-lugar-de-outra): o que estava errado era o cliente. Anular um recibo não muda nada aqui.
- **Um registo por cada identificação sem NIF** (2753): se o nome ou a morada mudaram, são dois. O código junta o do cliente a um resumo desses dados, como `C2-9f3a12bc45de6789`. Assim, uma fatura de antes de o cliente ter NIF não parece ter sido emitida com ele, e leva sempre o mesmo código, seja qual for o período. Não se emite nada a um cliente que tenha um código com esta forma, porque os dois não caberiam no mesmo ficheiro.
- **O tipo de um artigo** pode mudar entre documentos. Fica o da última venda.
- **O cabeçalho leva os dados de quem produz o programa**, como os documentos de formação. Assim, o ficheiro nunca parece a faturação verdadeira da empresa ([dúvida 6.2](duvidas-at.md)). Quando houver faturas reais, tem de passar a levar os da empresa.
- **Sem certificado, o cabeçalho diz que o ficheiro é só para desenvolver** (`HeaderComment`, 1.18), com a mesma frase do ecrã: o nome pode mudar-se, e quem o recebe pode nunca ter visto o aviso. O campo tem 255 caracteres para tudo o que haja a dizer, e a frase deixa mais de metade livre. Há um uso obrigatório que o programa ainda não faz: se as faturas forem emitidas por terceiros, em nome da empresa, o campo diz o NIF e o nome de quem as emite, e onde estão as bases de dados (Portaria n.º 302/2016, anexo I, 1, alínea h)). Vai ter de caber nos mesmos 255 caracteres, com o fuso horário do servidor, se um dia for preciso dizê-lo ([dúvida 4.2](duvidas-at.md)).
- **O fim** é o último dia do período ou, se ele ainda não acabou, o dia de hoje. Se houver um documento com data futura, que alguém confirmou, é essa data.

O ficheiro não leva assinaturas, porque o programa não tem certificado (dúvida 6.6). A dos recibos fica na base de dados mesmo depois, até o SAF-T ter um campo para ela (dúvida 5.6).

## Rascunhos

Os ecrãs gravam o rascunho enquanto a pessoa escreve, mesmo com linhas por acabar, para ninguém perder trabalho. Por isso, a base de dados aceita linhas sem artigo, quantidade, preço ou IVA. O que faltar só é recusado ao emitir. Só não se grava o que não cabe nas tabelas ou não aponta para nada: `NaN`, um dia que não existe, um artigo de outra empresa.

`Issuer::save_draft`, `open_draft`, `list_drafts` e `delete_draft` são as formas de trabalhar com eles. O que os ecrãs enviam está no [contrato](contrato.md).

**Gravar por cima de outra pessoa.** Cada gravação sobe a revisão do rascunho, e quem grava diz a que tinha. Se for antiga, nada se grava e devolve-se o que lá está, para o ecrã mostrar os dois. A impressão digital não serve para isto: muda quando alguém corrige a ficha de um cliente ou de um artigo, e quem estivesse a escrever recebia um conflito sem ninguém ter tocado no rascunho. Ao emitir é ao contrário: aí interessa tudo o que a pessoa viu, e é a impressão digital que conta.

**Repetir um pedido.** Quem cria um rascunho escolhe o identificador. Se a resposta se perder e o pedido for repetido, devolve-se o que já existe. Se o conteúdo for outro, é recusado. Ao gravar é igual: a mesma pessoa pode repetir o mesmo conteúdo com a revisão que tinha.

**Uma nota não passa a fatura.** Gravar uma fatura por cima do rascunho de uma nota apagava o que ela corrige, e por isso é recusado.

**O que já se recebeu.** O rascunho de uma venda pode ter pagamentos e retenções, seja a série de faturas ou de faturas-recibo. Se está tudo pago é a última coisa que se pergunta, e assim o rascunho passa de uma para a outra sem se reescrever nada. As regras estão em `servidor/src/paid.rs`:

- **Só uma fatura-recibo (`FR`) os leva.** Emitir uma fatura com eles é recusado, para não desaparecerem sem ninguém dar por isso. Uma nota nunca os tem, nem no rascunho.
- **Pagamentos e retenções dão o total, ao cêntimo**, e tem de haver pelo menos um pagamento ([dúvida 5.24](duvidas-at.md)). Um só pagamento pode não dizer o valor, e então é tudo o que falta.
- **A venda e o pagamento são do mesmo dia.** É o que a AT diz ([perguntas 5813 e 5855](fontes-da-lei.md)): se não coincidirem, passa-se uma fatura e depois um recibo. O dia da venda é o de cada linha. Um adiantamento tem na linha o dia em que se recebeu.
- **Um documento de um dia posterior aos dois pede confirmação** (`paid_earlier`). Devia ter saído no dia em que se recebeu (Código do IVA, artigo 36.º, n.º 1, alínea c)). Está atrasado, ou vai no lugar de um que se anulou, e o programa não sabe qual ([dúvida 5.25](duvidas-at.md)).

Depois de emitida, valem as regras de [uma fatura-recibo](#emitir-uma-fatura-recibo). Um rascunho sem nada disto fica com a impressão digital que sempre teve.

**Até 2000 linhas.** O [limite de um documento](#imprimir-um-documento-1) vale já ao gravar, com a mesma exceção.

**O que acabou não volta.** Um rascunho apagado ou já emitido não volta a existir, mesmo que um separador esquecido o tente gravar outra vez. As tabelas recusam-no, seja qual for a conta, mesmo uma que não possa ler documentos.

**Quem o escreveu.** Fica o código de quem o criou e o do último que o mudou. Vêm da sessão: a base de dados escreve-os, diga o pedido o que disser. Depois de emitido ou apagado, continuam em `deleted_drafts`, com o de quem o emitiu ou apagou. O nome de um serviço virá da sua credencial, que ainda não existe. Até lá, só pessoas escrevem rascunhos. Sem sessão, só a dona das tabelas os escreve, seja qual for a conta.

**Quem só lê** abre, lista e valida rascunhos. Ao gravar ou apagar, fica a saber que não pode antes de qualquer outro erro. Se alguém passar a só ler enquanto o seu pedido espera por outro, nada se grava.

**Os rascunhos de antes desta migração** não dizem quem os criou, nem quem os mudou pela última vez, nem quando. Quem os criou fica `null` para sempre. O resto fica `null` até alguém os gravar: nunca se inventa um nome nem uma data.

**Cliente por escolher.** Não é o mesmo que consumidor final, que também tem de ser escolhido. Enquanto ninguém escolher, o rascunho grava-se mas não se emite. Os rascunhos sem cliente que já existiam ficaram por escolher, porque não há como saber qual dos dois eram.

**O dia da fatura.** Sem data, a fatura leva a do dia em que é emitida. Quem a revisse às 23:59 e a emitisse às 00:01 ficava com outra data sem dar por isso. Por isso, a impressão digital de um rascunho sem data inclui o dia de hoje, no fuso da empresa. À meia-noite deixa de servir, e mostra-se tudo outra vez. O dia volta a comparar-se depois de esperar pela série. Preferimos isto a gravar a data ao rever, porque um rascunho guardado para amanhã deve sair com a data de amanhã, e a pedir o dia à parte, porque alguém se podia esquecer de o enviar. Os rascunhos com data mantêm a impressão digital que sempre tiveram.

### Validar sem emitir

`Issuer::check_draft` diz de uma vez tudo o que impede a emissão. Cada problema tem um código que não muda, a linha e o campo. Devolve também os avisos, à parte, e os totais. Não bloqueia nada, por isso não espera por quem está a emitir.

No fim, o rascunho passa pelo mesmo caminho da emissão, até antes de assinar. A emissão mantém as suas próprias verificações, e centenas de rascunhos ao acaso confirmam que as duas concordam.

Numa nota, a base de dados pára no primeiro problema. Por isso, a validação compara cada linha com o que resta da linha da fatura, com os mesmos limites. Se alguma pedir mais do que resta, a validação não dá totais: os do motor nunca passam o que resta, e pareciam aceites. A primeira nota sobre uma fatura valida-se depressa, mas as seguintes e as correções de IVA demoram muito mais ([o que isto não resolve](#o-que-isto-não-resolve)).

| Aviso | Fonte |
|---|---|
| A data é futura. Depois deste documento, a série recusa qualquer outro com uma data anterior à dele. Pede confirmação ao emitir | Despacho, 3.4.2 |
| O relógio está atrasado. Pede confirmação ao emitir | Despacho, 3.4.3 |
| A taxa de IVA de uma linha não é a que conhecemos para a região, o tipo de IVA e a data. Diz qual dos três pode estar errado. Pede confirmação ao emitir. Só nas faturas e na taxa nova de uma nota só de IVA | Código do IVA, [artigo 18.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva18.aspx). Pedir a confirmação é escolha nossa |
| Uma linha fica a zero, pelo preço ou por um desconto de 100%. Não pede confirmação. Só nas faturas | Código do IVA, artigos [3.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva3.aspx), n.ºs 3, alínea f), e 7, e [16.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva16.aspx), n.º 2, alínea b). Avisar é escolha nossa |
| O cliente não tem NIF, ou não se conhece a morada. São obrigatórios se for sujeito passivo de IVA, o que inclui quem tem atividade aberta por conta própria. Se a ficha disser que não é, não há aviso | [Código do IVA](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva36.aspx), artigo 36.º, n.º 5, alínea a) |
| O último dígito de um NIF português não bate certo com a conta conhecida. Pode ser um engano a escrever | Sem fonte oficial para a conta ([dúvida 6.13](duvidas-at.md)) |

**Porque é que uma taxa estranha não é recusada.** A lista do motor está em [`rates.rs`](../motor/src/rates.rs), com as fontes, e bate certo com o [folheto da AT para 2026](https://info.portaldasfinancas.gov.pt/pt/apoio_contribuinte/Folhetos_informativos/Documents/SFP-Taxas-2026.pdf). Os orçamentos para 2027 não mudam nenhuma percentagem. Mas o do Estado passa alguns bens para outra taxa (artigos 102.º a 104.º), e isso vê-se na ficha de cada artigo. O dos Açores lemo-lo como o parlamento o aprovou, e falta confirmá-lo no Diário da República. Recusar por causa de uma lista atrasada impedia alguém de passar uma fatura certa. A exceção são os 0% numa linha com imposto: continuam a ser recusados, porque o SAF-T pede um motivo para uma taxa a zero, e ainda não há nenhum para os alimentos de 2027 ([dúvida 3.6](duvidas-at.md)).

A taxa é a do dia em que o imposto se torna exigível (artigo 18.º, n.º 9): o da fatura ou, se ela sair fora do prazo, o último em que podia sair ([artigo 8.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva8.aspx), n.º 1). O que se recebeu adiantado conta no dia em que se recebeu (n.º 1, alínea c)). O programa não sabe se a fatura saiu a tempo nem se houve um adiantamento. Aceita a taxa do dia da fatura e a da data que estiver na linha, onde se escreve o dia da operação ou o do pagamento. Se não conhecer uma das duas, como a de outro país, não avisa.

**O que o aviso da linha a zero quer lembrar.** A linha é legal, mas o preço pode ter ficado esquecido. E dar um bem conta como uma venda, se o IVA dele foi deduzido: paga-se sobre o preço a que se comprou. Ficam de fora as amostras e as ofertas até 50 euros, enquanto todas as do ano não passarem cinco por mil das vendas do ano anterior. Um bónus também não paga: numa promoção "leve 3, pague 2", a terceira unidade é um desconto, e os descontos e bónus não entram no valor sujeito a imposto ([artigo 16.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva16.aspx), n.º 6, alínea b)). O programa não distingue uma coisa da outra.

As letras que o PDF não sabe escrever são um problema do campo onde estão, e a validação diz quais. Um nome, uma morada, uma descrição, uma unidade ou um motivo só com espaços ou letras invisíveis conta como vazio. Um rascunho grava-se na mesma. A ficha de um cliente ou de um artigo é que não. Uma letra invisível ou um espaço em qualquer sítio do NIF é recusado na ficha, na validação e na emissão. Na ficha, o NIF só pode ter as letras que a tabela aceita, que são menos do que as que o PDF sabe escrever. A validação segue a emissão, e não a tabela: uma ficha antiga com outra letra que o PDF escreva, como um travessão no lugar do hífen, continua a poder ser usada. Se o NIF ou o nome já estiverem [bloqueados por documentos](#fichas-de-clientes-e-artigos), a validação usa um código próprio, `locked_nif` ou `locked_name`, que diz o que fazer. `has_documents` fica para quem tenta mudar a ficha.

Uma linha sem IVA tem de dizer porquê (Despacho, 3.2.6), e a validação diz se falta. Não o preencher sozinha é escolha nossa. O ecrã só pode [propor o que alguém já escolheu](#o-preço-e-o-iva-habituais), à vista.

**Alguns motivos pedem alguma coisa a quem compra.** A validação e a emissão recusam-nos se o cliente não servir. A lista está num só sítio, em `ExemptionReason::buyer`:

| Motivo | O que o cliente tem de ser | Fonte |
|---|---|---|
| `M30` a `M35` | Sujeito passivo de IVA | [Código do IVA, artigo 2.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva2.aspx), n.º 1, alíneas i) a n) |
| `M40` | Sujeito passivo de IVA, ou outra pessoa coletiva registada para as aquisições intracomunitárias, que aqui conta como um. O programa não as distingue: a ficha tem de dizer que sim. Sem NIF, só avisa, e é leitura nossa: uma empresa de fora da União Europeia pode não o ter | Artigos [2.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva2.aspx), n.º 5, e [6.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva6.aspx), n.º 6, alínea a) |
| `M41` | Sujeito passivo registado noutro país da União Europeia | [Regime do IVA nas Transações Intracomunitárias, artigo 8.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/riti_rep/Pages/riti8.aspx), n.º 3, alínea b) |
| `M42` | Sujeito passivo de IVA | [Decreto-Lei n.º 21/2007](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto-Lei_21_2007_2901.pdf), regime em anexo, artigo 6.º, n.º 2. Quem pode comprar assim está no artigo 3.º, n.º 1 |
| `M43` | Sujeito passivo de IVA | [Decreto-Lei n.º 362/99](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/decreto-lei_362-99_de_16_de_setembro_i_serie.pdf), artigo 10.º, n.º 1 |
| `M16` | Qualquer pessoa, com o número de IVA na fatura. Um carro novo pode ir para um particular, e aí é o NIF dele | Regime do IVA nas Transações Intracomunitárias, artigos [27.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/riti_rep/Pages/riti27.aspx), n.º 5, e [28.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/riti_rep/Pages/riti28.aspx), n.º 1, alínea a) |
| `M46` | Qualquer pessoa, com o nome e a morada na fatura | [Decreto-Lei n.º 19/2017](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto_Lei_19_2017.pdf), artigo 4.º |

- **O NIF de um sujeito passivo tem de estar na fatura** ([artigo 36.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva36.aspx), n.º 5, alínea a)). Por isso, sem NIF também não há autoliquidação.
- **O NIF não diz se uma pessoa tem atividade aberta**: quem trabalha por conta própria usa o seu, e é sujeito passivo (artigo 2.º, n.º 1, alínea a)). Só se recusa se a ficha disser que é particular. Se não disser nada, avisa (`may_be_private`), para alguém lho perguntar. As pessoas têm NIF que começam por 1, 2, 3 ou 4 ([Decreto-Lei n.º 14/2013](https://files.diariodarepublica.pt/1s/2013/01/01900/0054200548.pdf), artigo 4.º, n.º 2).
- **Nas obras (`M31` e `M35`), a ficha não chega.** A uma pessoa com atividade aberta, só há autoliquidação se ela declarar que a obra é para a atividade, mesmo que só em parte. A uma entidade pública, só se ela informar que a obra é para uma atividade sujeita a IVA, também mesmo que só em parte. Vigora desde o [Ofício-Circulado n.º 25117/2026](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/instrucoes_administrativas/Documents/Oficio-Circulado-25117-2026.pdf), de 24 de junho (pontos 24, 25, 27, 28 e 38), para o IVA exigível a partir de 1 de julho (53). O [n.º 25132/2026](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/instrucoes_administrativas/Documents/Oficio-Circulado-25132-2026.pdf), de 21 de dezembro, repete-o para o IVA exigível a partir de 1 de janeiro de 2027 (pontos 12 a 18 e 30). O programa não o sabe, e não o recusa: pergunta-se à parte, em cada fatura.
- **Se o cliente tem direito a deduzir o IVA**, como pedem algumas destas alíneas, o programa não o sabe, e não o diz.
- **`M05` e `M44` servem a toda a gente**, e é leitura nossa: um bilhete para o estrangeiro ([artigo 14.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva14.aspx), n.º 1, alínea r)) ou um projeto para uma casa lá fora (artigo 6.º, n.º 7, alínea a)) vendem-se a um particular.
- **Uma nota só pergunta isto nas linhas que corrigem o IVA**, porque são as únicas em que alguém escolhe o motivo. As outras levam o da fatura, e têm de se poder fazer: são elas que corrigem o que saiu errado. Vale o que a ficha do cliente diz agora, com o NIF que está na fatura. Também não o pergunta um documento que [volta do seu duplicado](#recuperar-uma-fatura-que-a-cópia-perdeu): o cliente já o tem.

Nada disto serve para mostrar ao cliente. Um rascunho não tem número e não pode ser impresso (Despacho, 1.10).

## Fichas de clientes e artigos

`Issuer::create_customer`, `change_customer`, `create_product` e `change_product` recusam já o que nenhum documento poderia ter, como um nome com 101 caracteres ou um país por extenso. Os avisos sobre o NIF e a morada aparecem também aqui, porque depois do primeiro documento pode ser tarde para corrigir. Uma morada que não se conhece fica vazia na ficha. No documento fica gravado `Desconhecido`, que também vai no SAF-T, e o PDF não a mostra.

**Quem só deu o NIF não tem nome.** Só pode ser um particular (Código do IVA, artigo 36.º, n.os 5, alínea a), e 16), e a ficha tem de o dizer. A base de dados também o exige, em `customers_have_name`. No documento fica gravado `Omisso`, que vai no SAF-T: o nome é obrigatório lá, e a AT dá essa palavra para uma ficha só com o NIF (pergunta frequente 2755, [dúvida 6.16](duvidas-at.md)). Como a morada, o PDF não a mostra. Quem procura encontra a ficha pelo NIF, e nunca pela palavra. Nas listas por nome, fica depois de todos os outros, por ordem do NIF.

**O que o primeiro documento bloqueia**

| Campo | Regra do Despacho |
|---|---|
| O NIF | Já não muda. Só se pode acrescentar, se faltar ou for `999999990` (3.3.3) |
| O nome de um cliente sem NIF | Já não muda, até alguém acrescentar o NIF (3.3.4). Pode mudar nessa mesma gravação |
| A descrição de um artigo | Já não muda (3.3.5). Uma linha pode levar outra |

O código também não muda, por escolha nossa. O que ficou bloqueado não se recusa se ficar igual, mesmo que hoje não fosse aceite: ninguém o pode corrigir, e assim o resto da ficha continua a poder mudar.

Uma ficha antiga pode ter bloqueado um NIF ou um nome que já não se consegue emitir. No nome, acrescenta-se o NIF e corrige-se o nome ao mesmo tempo: gravar só o NIF é recusado, porque o nome continua errado. Se não houver NIF, ou se for ele que está errado, cria-se outra ficha para o mesmo cliente.

**Depois de criar outra ficha**, o programa trata as duas como clientes diferentes:

- as faturas antigas ficam na ficha antiga, e as notas sobre elas continuam a sair com os dados que lá estão;
- a lista de documentos do cliente e os valores por receber ficam separados;
- um recibo é de uma só ficha ([contrato](contrato.md)). Um pagamento de faturas das duas pede dois recibos;
- o SAF-T pode levar dois clientes com o mesmo NIF. A Portaria n.º 302/2016 só proíbe repetir o código (anexo I, 2.2.1).

**Códigos por escolher.** Quem não escrever um código recebe o próximo de uma contagem da empresa, que começa em 1, salta os que já existem e nunca repete um que já deu. Não parte do código mais alto que lá está, porque esse pode ser um NIF, e o seguinte seria o NIF de outra pessoa. Se alguém escrever à mão o mesmo código nesse instante, o servidor escolhe outro.

A ficha de um cliente pode dizer se ele é sujeito passivo de IVA: sim, não, ou não se sabe. Muda os avisos e, numa linha sem IVA, [os motivos que se aceitam](#validar-sem-emitir). Não vai para os documentos nem para a impressão digital. Um programa que não conheça este campo não o apaga ao gravar a ficha.

**Gravar por cima de outra pessoa.** Quem grava uma ficha diz a revisão que tinha, como num rascunho. Se for antiga, nada se grava e devolve-se a ficha atual. Sem isto, quem tivesse a ficha aberta repunha em silêncio uma morada que um colega já tinha corrigido, porque o pedido leva os campos todos.

A revisão conta o que as pessoas mudam. Não sobe quando o primeiro documento bloqueia a ficha, nem quando se grava o que já lá está. Quem a conta é a base de dados, e a aplicação não a pode escrever. Uma coluna nova conta sozinha.

**Repetir um pedido.** Com uma revisão antiga, mas o mesmo conteúdo que lá está, é um sucesso: ou a resposta se perdeu, ou outra pessoa gravou o mesmo, e nenhum trabalho se perde. Ao criar é igual. As fichas de antes desta migração começam na revisão 1.

### O email do cliente

Uma fatura só pode ir por via eletrónica se o cliente aceitar (Código do IVA, artigo 36.º, n.º 10, e Decreto-Lei n.º 28/2019, artigo 12.º, n.º 1). `Issuer::save_customer_email` guarda o endereço e o que ele respondeu: disse que sim, escreveu-o, está no contrato, não quer, ou ainda ninguém lhe perguntou. A lei não diz de que forma tem de aceitar.

- **As linhas ficam.** A AT pode pedir para ver o que se combinou com cada cliente, e isso tem de estar em dia (artigo 14.º do mesmo decreto-lei). Cada mudança é uma linha nova, e é a base de dados que escreve quem a fez e quando.
- **Um endereço que não prova nada apaga-se**, porque um dado pessoal não se guarda para sempre sem razão ([RGPD](fontes-da-lei.md), artigo 5.º, n.º 1, alínea e)). `Issuer::erase_customer_email` tira-o de todas as linhas desse cliente que o tenham, e escreve quem o apagou, quando e porquê. O resto da linha não muda, nem por SQL. Só há duas razões:

  | Razão | Quando serve |
  |---|---|
  | `never_accepted` | O cliente nunca aceitou receber nesse endereço |
  | `wrong_person` | O endereço estava errado e era de outra pessoa, mesmo que alguém tenha escrito que aceitou |

  O endereço que está na ficha não se apaga assim: muda-se ou tira-se primeiro.
- **Um endereço que o cliente aceitou fica**, também depois de deixar de se usar, porque é a prova do acordo. **Limite conhecido:** o programa ainda não o apaga quando o prazo acaba. Pela nossa leitura, são 10 anos depois da última fatura enviada para lá (artigos 14.º e 19.º).
- **O endereço e a aceitação gravam-se sempre juntos.** Com outro endereço, alguém tem de perguntar outra vez. Quem volta atrás passa a "não quer", e isso também fica registado.
- **Não está em `customers`**, porque os rascunhos copiam essa linha inteira. Assim, um endereço nunca chega a um documento nem ao resumo dele, e gravá-lo não sobe a revisão da ficha.
- **O ficheiro SAF-T leva o endereço**, em `Email` (2.2.10). Um campo sem asterisco só se pode deixar de fora quando o programa não sabe o que lá pôr ([pergunta 2739](fontes-da-lei.md) e alínea d) do ponto 1 do anexo I da Portaria n.º 302/2016). É o último que está na ficha, tenha o cliente aceitado ou não. Tirá-lo da ficha tira-o dos ficheiros seguintes, e não dos que já se entregaram.
- **Só um endereço**, sem nome à volta, espaços, vírgulas ou quebras de linha. Com uma quebra de linha, alguém podia juntar outro destinatário à mensagem. As letras com acentos também se recusam, porque nem todos os servidores as aceitam. A base de dados volta a conferi-lo.
- **Depois de se repor uma cópia, não se pode enviar nada** até alguém gravar o email outra vez, mesmo igual (`is_from_a_copy`). O cliente pode ter mudado de ideias depois de a cópia ser feita, e ninguém o saberia.
- **A pesquisa não procura nele**, e as listas não o mostram.

`CustomerEmail::to_send` diz para onde pode ir um documento, ou porque é que não pode: falta o email, veio de uma cópia, ainda ninguém perguntou, ou o cliente não quer.

**Procurar.** `list_customers` procura no nome, no código e no NIF, e `list_products` na descrição e no código. Cada palavra pode estar em qualquer um deles e por qualquer ordem: `joao silva` encontra `João Manuel Silva`, e `599 999 993` encontra o NIF. A partir da oitava palavra, o resto procura-se junto, tal como foi escrito. Um texto com mais de 300 letras não encontra nada, porque nenhuma ficha tem tantas. Os acentos e as maiúsculas não contam: `joao` encontra `João`, e `Álvaro` aparece no `A`. Não depende da língua com que a base de dados foi criada. Cada pesquisa lê todas as fichas da empresa. São milhares, e não milhões, por isso não há um índice.

O texto onde se procura já está guardado sem acentos e em minúsculas, em colunas que o Postgres calcula sozinho quando a ficha muda (`0023_search.sql`). Não contam para a revisão.

**Com um erro de escrita.** Se nada tiver o que se escreveu, procuram-se os nomes parecidos: `oficna` encontra `Oficina`. São 10 no máximo, os mais próximos primeiro, e a resposta diz que são só parecidos.

- Uma palavra pode ter uma letra a mais, a menos, trocada por outra, ou duas pela ordem errada. A partir de 8 letras, pode ter dois erros. Também pode estar por acabar, e nesse caso só pode ter um.
- Uma palavra certa pode estar em qualquer sítio do nome ou do código, como na pesquisa normal. `hora consutloria` encontra o artigo `Consultoria` com o código `HORA`.
- **O que tem algarismos nunca se adivinha.** Um NIF, um código ou uma medida parecidos são de outra pessoa ou de outro artigo. Têm de estar no nome inteiros e iguais, ou ser o princípio do código ou do NIF. Se um não bater certo, não há parecidos: `parafsuo M6` não encontra `Parafuso M8`. Uma palavra sem algarismos também nunca se compara com uma que os tenha: `xpta` não encontra `XPT0`. Isto vale para tudo a que o Unicode chama número: `５９９`, de um teclado japonês, é 599, mas `²`, `½`, `Ⅷ`, `①` ou `٥` só são iguais a si próprios. `10²` não é 102, e um número que o programa não sabe ler nunca se ignora. As letras também não, sejam de que alfabeto forem e seja qual for a língua da base de dados.
- **Os pedaços que fazem exatamente 9 algarismos leem-se juntos**, sem espaços, pontos nem traços, como num NIF ou num telefone. O `PT` de um NIF e o `+351` de um telefone não contam. Os outros números ficam como se escreveram, porque 1.5 não é 15, e nenhum se ignora. Dois números seguidos são dois, e uma data nunca é um pedaço de outro. Quando somam 9 por acaso, há um [limite conhecido](contrato.md#procurar-um-cliente-ou-um-artigo).
- **Qualquer traço conta como um hífen.** Com espaços à volta, separa duas coisas, como em `912345678 - 913456789` ou `Obra 123 - 25/11/2026`. Só faz parte de um número se estiver entre todos os pedaços dele, como em `599 – 999 – 993`, ou se não houver mais nada.
- **Dois pedaços nunca são os dois o princípio do mesmo NIF:** `599 599` não encontra o 599999993. Mas `50 501` encontra quem tem o código 50 e o NIF 501234560, porque cada um é o princípio de uma coisa diferente.
- Uma palavra com menos de quatro letras tem de estar certa. Com mais de seis palavras e números, não se procuram parecidos.
- Só se procura nas fichas da empresa, com as mesmas regras de separação. Não há uma lista de palavras comum.

O mesmo código lê a ficha e o que se procura (`without_numbers` e `only_numbers`), para os dois ficarem sempre cortados nos mesmos sítios.

Usa a função `levenshtein` da extensão `fuzzystrmatch`, que vem com o Postgres. É das que [a dona da base de dados pode criar sem ser administradora](https://www.postgresql.org/docs/18/contrib.html). Não faz parte da migração: o `migrate` cria-a no fim, se puder, e nem a falta dela nem uma recusa do Postgres impedem nada. Só deixa de haver parecidos. [O que fazer nesse caso](servidor-http.md#procurar-com-erros-de-escrita) está no guia.

Medido a 28 de dezembro de 2026, com 50 mil clientes inventados, num MacBook com M5 Pro ocupado com outros trabalhos (carga de 24 a 33). Os tempos de antes são só da base de dados. Os de agora são da biblioteca inteira, com a sessão, por isso a diferença verdadeira é maior:

| Pesquisa | Antes | Agora |
|---|---|---|
| Com o nome certo | 94 a 151 ms | 22 a 55 ms |
| Com um erro, incluindo a pesquisa certa que não encontra nada | não encontrava | 103 a 227 ms |

Calcular as colunas novas levou 5,8 s, uma só vez, ao migrar.

De 160 palavras com um erro ao acaso, 158 apareceram entre os 10 resultados. As outras duas tinham ficado com três letras. Os nomes saíram de uma lista de 110 palavras, por isso com nomes verdadeiros serão menos. A alternativa era a extensão `pg_trgm`: na mesma máquina, encontrou 133 das mesmas 160, e o índice dela não se usa com as regras de separação.

### O preço e o IVA habituais

Um artigo pode ter um preço, uma categoria de IVA e um motivo de isenção habituais. Só servem para preencher uma linha nova. Nenhum documento os lê, e emitir nunca os muda. Não entram na impressão digital de um rascunho, por isso mudar um preço não obriga ninguém a rever o que já tinha escrito. Mudam sempre, mesmo depois do primeiro documento: o Despacho só bloqueia a descrição (3.3.5).

**A percentagem nunca se guarda na ficha.** Sai da categoria, da região e do dia, pela tabela do motor (`motor/src/rates.rs`). Se uma taxa mudar, basta mudá-la lá, e as fichas ficam certas. **Se for o artigo a mudar de lista**, como da taxa reduzida para a normal, é preciso mudar a categoria na ficha. O programa não sabe em que lista está cada artigo.

`Issuer::propose_line` junta a ficha com a última venda desse artigo ao mesmo cliente:

| Situação | O que propõe |
|---|---|
| O cliente já comprou o artigo | O preço e o IVA dessa venda, com a taxa do dia da operação |
| Alguém preencheu depois uma ficha que estava vazia | O mesmo: isso não diz nada sobre quem já comprava |
| Alguém mudou o preço ou o IVA na ficha depois dessa venda | Os dois, e a pessoa escolhe: o preço da venda pode ter sido combinado com o cliente, e a taxa de um cliente nunca muda em silêncio |
| O mesmo, mas a venda foi sem IVA por causa de quem compra | O IVA da venda. A ficha só fala do artigo |
| O cliente nunca o comprou, ou é um consumidor final | A ficha |
| A venda foi noutra região, ou noutro país | O IVA dessa região, também quando a categoria vem da ficha, porque é provável que o cliente lá continue. Não se conhecem as taxas de outros países, e essa fica por escrever |
| A unidade do artigo mudou desde a venda | O preço da ficha, ou nenhum |
| A lei já não tem o motivo de isenção na data da fatura | Esse não, e diz que motivo era. Fica o da ficha, se houver |
| Ninguém sabe | Nada |

**O preço e o IVA têm datas separadas na ficha.** Subir um preço em janeiro não pode pôr em dúvida o IVA de um cliente que nunca o teve. A venda seguinte fica a ser a mais recente, e por isso só se pergunta uma vez. A proposta traz o dia de cada uma, no fuso da empresa, para a pessoa saber desde quando a ficha diz aquilo. Uma ficha que nunca disse outra coisa não tem dia: preenchê-la pela primeira vez não fica registado.

**Um motivo de isenção confirma-se sempre.** O motor só sabe em que datas a lei teve cada um, e compara-as com a data da fatura, como a validação. Se a empresa saiu do regime de isenção, ou se a autoliquidação ainda serve para aquela venda, só a pessoa sabe, e [o ecrã pergunta-lho](contrato.md#escrever-uma-linha).

**Alguns motivos dependem de quem compra, e não do artigo:** a autoliquidação (M30 a M35 e M40 a M43), as exportações (M05), as vendas para outros países da União Europeia (M16), as regras do artigo 6.º do Código do IVA (M44) e as vendas a viajantes (M46). A lista está em `ExemptionReason::depends_on_customer` e é escolha nossa, tirada do que diz cada artigo. A ficha recusa-os, porque os propunha a toda a gente. Escolhem-se na linha, e depois vêm da última venda.

**O desconto da última venda não entra na proposta.** Vem ao lado, para o ecrã o oferecer.

**O preço é o de uma unidade.** Se a unidade do artigo mudar, o preço da ficha apaga-se, a não ser que se escreva outro na mesma gravação. Fica guardado o que saiu, em `dropped_price`, até haver um novo. Assim, a resposta di-lo, e repetir o mesmo pedido continua a resultar.

**As vendas que não contam** são as anuladas e as que foram creditadas por inteiro. Nesses casos conta a anterior. Uma devolução de parte das unidades não muda nada. Se uma nota corrigiu o IVA, propõe-se o corrigido, que conta a partir da data da nota.

**Para o preço, também não contam** as que tiveram o preço corrigido por uma nota, nem o que se deu, a zero ou com 100% de desconto. Continuam a dizer o IVA do cliente, e por isso o preço pode vir de uma venda e o IVA de outra mais recente. O que se deu só conta para o IVA se tiver uma taxa, ou um motivo que dependa de quem compra: outro qualquer pode lá estar só por ser grátis.

**Só se olha para os documentos mais recentes do cliente:** até 200, e sem começar mais nenhum depois de 4000 linhas. Se a venda for mais antiga, vale a ficha. Com 200 faturas de 2000 linhas, que é o máximo de cada uma, a proposta levou 22 a 78 ms, medida a 28 de dezembro de 2026, seis vezes seguidas, num MacBook com M5 Pro ocupado com outros trabalhos (carga de 25). Se a mesma fatura tiver o artigo em várias linhas, conta a primeira. A venda não se confere, como numa lista: se alguém a tiver alterado, quem o descobre é a emissão.

**Sem venda anterior, a região é a do fuso horário da empresa.** Quem vende noutra região escolhe-a na linha, e a partir daí a última venda já a leva.

**Quem só lê** vê os valores habituais, como o resto da ficha, mas não pede propostas, porque não fatura.

**Quando houver faturas verdadeiras**, as vendas de formação não podem servir de proposta para elas. Hoje só há documentos de formação.

## Listas

Os documentos vêm do mais recente para o mais antigo, pela hora a que foram gravados. Os do mesmo segundo seguem o número dentro da série. O identificador não serve de ordem, porque vem do rascunho. Podem pedir-se só os de um cliente. Uma nota diz que fatura corrige, e uma fatura diz se tem uma nota de crédito que ainda conte. Os rascunhos vêm pela ordem em que foram criados, que não muda enquanto alguém passa as páginas. Nos que já existiam, essa data vem do identificador, se ele a tiver.

As fichas vêm por nome ou por descrição. Para continuar, basta o identificador da última, e o nome de um cliente não fica nos registos de ninguém. Se alguém mudar entretanto o nome dessa ficha, a página seguinte continua a partir do sítio novo, e pode saltar ou repetir algumas.

Cada página continua a partir da última linha da anterior, e não de um número de página. Assim, ler a página do meio custa o mesmo que ler a primeira, e nada se repete se alguém emitir entretanto. Não há total, porque contar obrigava a ler a empresa inteira.

Uma lista não confere se os documentos foram alterados. Antes de mostrar ou imprimir um, é preciso pedi-lo.

## Imprimir um documento

`Issuer::print` devolve o PDF de um documento emitido. Usa só o que ficou gravado, e confere-o antes: um documento alterado não se imprime, e a empresa pára.

**O que o papel diz grava-se ao emitir** (`servidor/src/sheet.rs`): todas as palavras, os valores e o texto do código QR. O original e todas as 2.ªs vias saem daí. Assim, têm sempre o mesmo conteúdo (Despacho, 2.2.15), mesmo que o cliente mude de morada, que o programa mude uma frase ou que o original só se tire um ano depois.

- **Está em tabelas à parte,** `document_sheets` e `receipt_sheets`, em `text` e só de acrescentar. O documento tem o resumo da folha, em `sheet_hash`, que entra no resumo dele. Se não baterem, ou se a folha faltar, não se imprime e a empresa pára.
- **A folha tem de dizer o que o documento diz.** Ao emitir, ao imprimir e na verificação de todos os dias, o programa compara o número, a data, o NIF de quem vende e o de quem compra, o valor de cada linha, a base e o IVA de cada taxa, os totais, o ATCUD, os 4 caracteres da assinatura, o aviso de formação e o código QR.
- **Vai na transação que emite.** Uma falha a gravá-la desfaz tudo, e o número volta a servir para o seguinte. Um gatilho confere no fim que o documento a tem, e vale para qualquer conta. A aplicação deixou de poder chamar as funções de emitir que não a recebem, por isso uma versão anterior do programa também não emite nesta base. Mesmo assim, não a arranques: se já lá houver um documento com folha, ela não a conhece, faz outro resumo e [pára a empresa](servidor-http.md#atualizar).
- **Os avisos de uma anulação e de uma 2.ª via não estão lá.** São de depois de emitir, e juntam-se ao fazer o PDF.
- **O número do certificado, quando houver, também vai na folha.** A frase que o ponto 2.2.2 do Despacho manda pôr no papel grava-se ao emitir, como as outras. O programa que desenha nunca a junta.
- **As letras decidem-se nessa altura.** Uma letra nova no programa que desenha não muda o que já se emitiu. A lista das que se podem imprimir só pode crescer.
- **`format` diz como está escrita.** Quem mudar o que uma folha tem faz um número novo, e o programa continua a ler os anteriores. O texto do código QR fica sempre no mesmo sítio, para uma versão antiga o comparar com o documento. Se encontrar um número que ainda não conhece, recusa imprimir: diz a quem pediu que o documento está guardado e que é preciso atualizar o programa, e explica-o nos registos. A empresa continua a emitir, porque nenhum documento mudou.
- **Os documentos de antes não têm folha.** Saem com as palavras do programa que os imprime. São todos de formação. A migração escreveu em `series_before_sheets` até que número de cada série é assim, e ninguém acrescenta lá mais nada. Do número seguinte em diante, a falta da folha pára a empresa.
- **Um documento recuperado, e o que o refere, ainda não têm folha.** O papel deles precisa do número do original (Despacho, 2.2.10 e 2.5.7), e o programa ainda não o escreve. Por isso também não se imprimem.

Qualquer pessoa da empresa o pode pedir.

**Quem escreve e quem desenha.** O servidor decide todas as palavras, em `servidor/src/print.rs`. Um programa à parte só as põe na página. Corre uma vez por documento, recebe texto e devolve o PDF. Assim, uma falha a desenhar nunca pára quem emite faturas, e o servidor não fica com as 290 bibliotecas de que o desenho precisa. O que um diz ao outro está em [assinar-e-imprimir.md](assinar-e-imprimir.md).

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
| Só o NIF, se o cliente não deu mais nada e não for sujeito passivo | Código do IVA, artigo 36.º, n.os 5, alínea a), e 16 |
| Código QR com 30 mm ou mais, com o ATCUD logo acima. Não muda depois de uma anulação | Especificações técnicas, secção 2; Portaria n.º 195/2020, artigo 4.º, n.º 3; pergunta frequente 4443 |
| "2.ª via, não é o original", em todos menos no primeiro | Despacho, 2.2.15 ([dúvida 6.11](duvidas-at.md)) |
| "DOCUMENTO ANULADO" | Pergunta frequente 2764 |

**Nunca aparece** "Processado por programa certificado", porque ainda não há certificado.

**O desenho é um só**, a preto e branco, feito por nós (Despacho, 3.2.9). A empresa ainda não pode mudar nada ([dúvida 5.4](duvidas-at.md)). O logótipo dela também não aparece, porque um documento de formação leva os dados de quem produz o programa. O cliente está à direita, a pensar na janela dos envelopes, mas ainda não o experimentámos com um.

O primeiro PDF fica em `audit_log`, e um índice da base de dados recusa um segundo original. Se a resposta se perder no caminho, o seguinte já diz que é 2.ª via, porque ninguém sabe se o cliente recebeu o outro.

**Fazer o PDF não prende nada.** Enquanto o programa trabalha, não há ligação à base de dados nem bloqueio, e o documento pode ser anulado ou corrigido. Antes de o entregar, volta a ver-se se a sessão continua aberta e se o PDF ainda diz a verdade. Se o documento foi anulado, ou se outra pessoa já levou o original, esse PDF deita-se fora e faz-se outro. Se o programa encravar, ao fim de 20 segundos diz-se que demorou demais, e o original continua por fazer.

**Só se emite o que se consegue imprimir.** A Inter tem os alfabetos latino, grego e cirílico. Um nome em chinês, ou com um emoji, recusa-se antes de assinar, e o programa diz que letras são. O mesmo acontece a letras lidas da maneira errada, a ícones copiados de páginas web e a textos que não mostravam nada: nome, morada, descrição, unidade ou motivo. Um NIF com uma letra que ninguém vê ou que o PDF não sabe escrever, como quando se copia de uma página, recusa-se ao emitir. A ficha é mais exigente, porque depois do primeiro documento o NIF já não muda: só aceita as letras, os algarismos e os sinais que um NIF pode ter, e recusa, por exemplo, um travessão no lugar de um hífen. Um documento de antes desta regra continua a ter PDF, com um quadrado vazio (□) no lugar de cada letra que falta, e continua a poder corrigir-se: a nota só verifica o que ela própria acrescenta, porque o cliente e a unidade vêm da fatura, e a descrição também, se ninguém a mudar. A lista está em `servidor/src/letters.rs`, e um teste compara-a com a do programa que faz o PDF. É uma regra nossa: quem se chamar assim tem de usar o nome em letras latinas. Se a ficha já tiver documentos, vê [o que ainda se pode mudar](#fichas-de-clientes-e-artigos).

**O que ninguém vê não se imprime.** Tabulações, marcas de direção e espaços que não partem a linha podem estar gravados, porque o SAF-T os aceita. O PDF tira-os ou troca-os por espaços normais. Um fim de linha também passa a espaço: uma descrição pode ter cem, e ocupava mais do que uma página.

O texto dos clientes nunca é código, e o desenho não lê ficheiros, rede nem relógio. O ficheiro é um PDF/A-2a: traz as letras, não tem código (Decreto-Lei n.º 28/2019, artigo 29.º) e pode ser lido em voz alta. A lei não pede esse formato. O mesmo documento dá sempre os mesmos bytes.

## Enviar por email

O PDF de um documento ou de um recibo envia-se com a sessão de quem pede. Quem fala com o servidor de email está atrás de uma interface (`Mailer`). **Por agora, ninguém está do outro lado:** o programa responde sempre que não tem servidor de email, a não ser que [se peça para fingir](servidor-http.md#quem-produz-o-programa), ao experimentar. O que os ecrãs fazem está em [contrato.md](contrato.md#enviar-um-documento-por-email).

**São três passos, e o programa pode parar entre quaisquer dois:**

1. Desenha o PDF, e só depois grava em `sent_emails` que vai seguir, com o documento bloqueado (`Issuer::prepare_document`). Até aqui, um erro quer dizer que nada seguiu.
2. Entrega a mensagem ao servidor de email (`Issuer::hand_over`). Nesta altura não há nenhuma transação aberta. Se não houver resposta 40 segundos depois do primeiro passo, desiste. Se gravar esse passo demorou mais de 10 segundos, a mensagem já nem sai.
3. Grava o que ele respondeu. Se não conseguir, seja porque for, diz que pode ter seguido.

| O que ficou gravado | O que se lê | O original |
|---|---|---|
| Nada | Não seguiu | Continua por entregar |
| Que vai seguir, há menos de um minuto | A enviar. Nesse minuto, o documento não se anula nem se envia outra vez | Conta como entregue |
| Que vai seguir, há mais de um minuto | Pode ter seguido. Uma resposta que chegue depois já não se grava, porque alguém pode ter enviado outro | Conta como entregue |
| Aceite | O servidor de email aceitou. **Não quer dizer que chegou** ([RFC 5321](https://www.rfc-editor.org/rfc/rfc5321.html), 6.1) | Entregue |
| Recusado, e quem pode fazer alguma coisa | Não seguiu | Continua por entregar |

- **Não há fila nem processo que envie sozinho.** Uma cópia reposta não envia nada, e quem reponha uma fica a saber que o documento pode já ter seguido.
- **Um documento de formação só vai para o email da própria empresa.** Quem o confere é um gatilho da tabela, que também decide se é o original, quem enviou e a que horas. Nem um erro no programa o manda ao cliente.
- **Quem envia diz o que viu** (`Emails::fingerprint`): o endereço, o texto, para onde vão as respostas, se era o original e o que já tinha seguido. Se alguma coisa mudou, também enquanto o PDF se desenhava, nada segue.
- **Um endereço marcado como engano deixa de ser conhecido.** Da vez seguinte, alguém tem de dizer que está certo.
- **Repetir o mesmo pedido nunca envia outra vez.** Diz só o que aconteceu ao primeiro.
- **Se a sessão de quem envia acabar a meio**, o programa já não pode gravar a resposta, e lê-se que pode ter seguido.
- **Não se guarda a mensagem nem o PDF**, porque os dois se fazem outra vez. O endereço não vai para o `audit_log` nem para os registos do programa.

**O endereço fica com o envio**, porque diz para onde foi o documento, e não se guarda para sempre ([RGPD](fontes-da-lei.md), artigo 5.º, n.º 1, alínea e)):

- **Num envio certo, dez anos completos depois do ano do documento.** É o prazo dos livros, dos registos e do que lhes serve de suporte ([Decreto-Lei n.º 28/2019](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto_Lei_28_2019.pdf), artigo 19.º, n.º 1). Que isso inclui o endereço de um envio é leitura nossa. Até lá, pode recusar-se um pedido para o apagar (RGPD, artigo 17.º, n.º 3, alínea b)). O de um documento de 2026 pode apagar-se a partir de 1 de janeiro de 2037, à hora da empresa.
- **Num envio para a pessoa errada, três anos depois de um administrador o marcar** (`Issuer::mark_email_mistake`). O endereço é de alguém que não é cliente. A empresa tem de documentar o que aconteceu (RGPD, artigo 33.º, n.º 5), e a lei não diz que tem de guardar o endereço: é leitura nossa, porque sem ele não se sabe para quem foi. Os três anos são os que quem foi lesado tem para pedir uma indemnização ([Código Civil, artigo 498.º](https://www.pgdlisboa.pt/leis/lei_mostra_articulado.php?artigo_id=775A0498&nid=775&tabela=leis), n.º 1).

A partir desse dia, um administrador apaga-o (`Issuer::erase_sent_address`). O de um engano também antes, se disser que sabe o que perde. **Nada se apaga sozinho**, e o resto da linha fica.

## Antes de haver certificado

Hoje o programa só tem formação, e recusa tudo o resto. **A versão que vier a ter um certificado não pode sair sem isto:**

- **O certificado de um documento é sempre o da série dele, e nunca o que o programa tem nesse dia.** Só emitir compara os dois: um documento novo precisa de uma série com o certificado do programa. Imprimir, exportar e conferir usam o da série. Se o número do certificado mudar um dia, as faturas verdadeiras de antes continuam a imprimir-se e a exportar-se, com o número que tinham. Hoje `Mode::of` recusa qualquer diferença também ao imprimir e ao exportar, porque só há um caso. Isso tem de mudar.
- **Uma série de antes do certificado não pode impedir o SAF-T das outras.** Hoje uma só série que o programa não conheça impede o ficheiro da empresa inteira (`Mode::of_company`). O ficheiro das séries verdadeiras tem de sair, sem as de formação ou com o que a AT disser delas ([dúvida 6.6](duvidas-at.md)).
- **Quem estava em formação precisa de séries novas.** Ao emitir ou validar numa antiga, a recusa é `series_before_certificate`: "Esta série é de antes do certificado. Peça outra a quem gere o programa." Já existe, mas hoje ninguém a recebe. As séries criam-se com um comando no servidor, por isso quem aloja tem de saber disto antes de atualizar.
- **Uma nota, um recibo ou uma fatura substituta só pode tratar de documentos de séries iguais à sua**, na formação e no certificado. O programa já o impõe (`Mode::check_related`). Se o número do certificado mudar, uma nota nova sobre uma fatura do número antigo também é recusada, e não pode ficar assim: é preciso saber da AT em que série se corrige.
- **O cabeçalho das faturas verdadeiras é o da empresa**, e não o de quem produz o programa. O do SAF-T também.
- **O nome do ficheiro e os avisos da exportação** têm de depender do certificado, e não de `training` ([servidor-http.md](servidor-http.md)).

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

Cada documento, com três linhas, ocupa cerca de 1350 bytes em tabelas e 500 em índices. Foi medido antes dos dois índices das listas e de `deleted_drafts`, que acrescentam uma linha pequena a cada emissão. O efeito no tempo ainda não foi medido.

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
| **Assinaturas e conteúdo (`Checker::verify`)** | **6,4 s ± 1% por 100 mil documentos** |

Mediu-se outra vez a 28 de dezembro de 2026, já a ler os documentos um a um e com a máquina muito mais ocupada (carga entre 24 e 48): 8,2 s ± 12% por 100 mil documentos, com 10 MB de memória.

**Desde 30 de dezembro de 2026, também se leem [as folhas](#imprimir-um-documento), e isso custa cerca de 40% mais.** Medimos as duas versões à vez, com 20 mil documentos e a máquina ocupada (carga entre 21 e 29): 1,5 s e 1,6 s sem as folhas, 2,4 s e 1,9 s com elas. Com 100 mil, na mesma máquina, foram 10,5 s sem e cerca de 13 s com. A memória é a mesma. Quase todo o tempo a mais é o Postgres a ler as folhas: compará-las no programa leva 0,3 s por 100 mil.

**Um documento lê-se com `document_read`.** Dá uma linha em vez de um valor, e por isso o Postgres planeia as consultas dela uma vez por cada mil documentos. `document_json` dá o mesmo texto para quem lê um só, mas dentro de uma consulta voltava a arrancá-las em cada documento. Medimos as duas maneiras à vez, com 20 mil documentos, com as folhas e a máquina ocupada (carga entre 18 e 27):

| | Com `document_json` | Com `document_read` |
|---|---|---|
| Conferir, 20 vezes cada uma | 1,8 a 3,5 s, metade até 2,4 s | 1,5 a 4,9 s, metade até 2,1 s |
| Exportar o ano, 4 vezes cada uma | 7,2 a 11,2 s, metade até 9,0 s | 5,4 a 7,2 s, metade até 6,1 s |

**Uma coluna nova com um número tem de sair de lá como texto.** O resumo de cada documento faz-se desse texto: se sair como número, nenhum documento com ela se volta a conferir. O teste `every_number_is_read_as_text` percorre todas as colunas `numeric`, também as dos recibos, e falha se faltar alguma.

O ganho ao conferir é pequeno: a nova foi mais rápida em 15 dos 20 pares. As tabelas de baixo são de antes disto, e falta repeti-las com a máquina livre.

### Exportar o SAF-T

Mede-se com `scripts/measure-export.py`. Uma empresa com 100 mil documentos num ano, em 20 séries, com 2000 clientes e 5% de anulados. Cada exportação correu num processo só dela, três vezes. O tempo inclui conferir a empresa inteira.

| | Tempo | Memória do processo | Ficheiro |
|---|---|---|---|
| Só conferir (`Checker::verify`) | 6,6 s ± 1% | 22 MB | |
| Um mês, com 8320 documentos | 7,6 s ± 1% | 26 MB | 15 MB |
| **O ano, com 100 mil documentos** | **18,3 s ± 4%** | **33 MB** | **177 MB** |

O Postgres é o dos testes, com só 16 MB para guardar dados em memória, e a máquina tinha outros programas a gastar três núcleos. Com 128 MB, o ano demorou 16,8 s ± 1%. À mesma proporção, mil documentos demoram cerca de 0,2 s. Isso já não foi medido.

**A tabela é de antes de os documentos se lerem um a um.** Agora o processo ocupa 10 MB a conferir e 11 MB a exportar os mesmos 100 mil. Para comparar os tempos, corremos as duas versões à vez sobre os mesmos 20 mil documentos, em quatro conjuntos de seis voltas: com nenhum, 5% e metade anulados, e outra vez com 5% e a versão final, porque as três primeiras davam a vez aos outros pedidos vezes demais.

- **Ao conferir, não se viu diferença.** Demorou em média entre 0,84 e 1,01 vezes o que demorava.
- **Exportar pode demorar um pouco mais.** Ficou em média entre 1,01 e 1,27 vezes o que demorava, e o programa gasta cerca de 25% mais processador na versão final. Com mais anulados não ficou pior.
- **Isto não chega para ter a certeza.** A máquina estava muito ocupada (carga entre 19 e 48), e em todos os conjuntos o intervalo inclui o tempo de antes. Falta medir num servidor livre.

Estas medições também são de antes de os documentos se lerem um a um. A 28 de dezembro de 2026, com a máquina muito mais ocupada (carga entre 14 e 24), um ano inteiro com 5000 documentos demorou 1,7 s ± 19% e deu 9 MB. Com 50 mil, demorou 15,8 s ± 6% e deu 89 MB. É quase o dobro da proporção de cima: quanto demora depende do que mais estiver a correr.

**Exportar não faz esperar quem emite.** Mede-se com `scripts/measure-export.py 50000 --issuing`: o mesmo programa exporta um ano com 50 mil documentos enquanto alguém emite, uma fatura a seguir à outra, na mesma empresa. Três voltas, com a máquina também ocupada (carga entre 8 e 17):

| | Metade até | 95% até | A pior |
|---|---|---|---|
| Emitir, sem mais nada | 5 a 8 ms | 5 a 12 ms | 50 ms |
| Emitir durante a exportação, que demorou entre 11 e 14 s | 4 a 6 ms | 9 a 13 ms | 39 ms |

A exportação lê uma fotografia da base de dados, e não bloqueia nada do que a emissão precisa. Só medimos uma de cada vez, e antes de cada transação passar a [escolher os seus planos](#uma-empresa-que-cresce-depressa), o que acrescenta alguns milissegundos a cada emissão. Falta repetir as duas medições com a máquina livre.

### Listar recibos e o que falta receber

Uma empresa com 100 mil faturas, das quais 90 mil têm um recibo, metidas diretamente na base de dados. Páginas de 50, três vezes cada, com a máquina ocupada por outros testes.

| Lista | Tempo |
|---|---|
| O que falta receber | 0,14 a 0,26 s |
| O que há a devolver | 0,11 a 0,15 s |
| Todos os recibos, ou os de um cliente | 0,04 a 0,10 s |
| Os recibos de uma fatura | cerca de 1 ms |

Estas listas leem a empresa inteira, menos a dos recibos de uma fatura, e por isso crescem com ela.

### Passar e conferir recibos

Uma empresa com 4000 faturas e um recibo em cada duas, com a máquina ocupada. Um recibo de um documento levou quase sempre entre 6 e 36 ms, um de 100 levou 0,15 a 0,27 s, e um de 700 levou 1,1 s. Conferir a empresa inteira levou cerca de 0,5 s. Foi antes de os recibos se assinarem.

### Uma empresa que cresce depressa

O Postgres guarda em cada ligação a maneira de fazer cada consulta. Feita quando a empresa tinha poucos documentos, lê-os todos vezes sem conta quando já tem muitos, até o Postgres os voltar a contar, o que faz de tempos a tempos. Por isso, cada transação começa sem os planos das anteriores. O teste `a_company_that_grows_does_not_slow_down` emite sete faturas, junta 5000 documentos sem o Postgres os contar, e depois emite uma fatura e uma nota, recebe, lista e anula tudo, sempre na mesma ligação. Medido a 29 de dezembro de 2026: 530 milhões de linhas lidas com os planos antigos, e cerca de 6 mil sem eles. Se o Postgres já os tiver contado, dá igual.

Tem um preço, porque cada transação volta a escolher os seus planos. Com 4000 faturas e uma só empresa, emitir uma fatura passou de 3 para 11 ms, um recibo de 5 para 10 ms, e a verificação diária de 0,33 para 0,37 s.

### Imprimir um documento

Com o programa que desenha as faturas, que já não está neste repositório ([pedido 2](duvidas-at.md#pedido-2-código-aberto)). Foi compilado para produção e corrido uma vez por documento, três vezes cada. A máquina estava ocupada com outras compilações, por isso os tempos são por cima.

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

- **Uma regra que esconde as linhas a quem não tem sessão**, em vez de dar erro. É o mais habitual, e fazia parar empresas sem haver nada de errado.
- **Dizer à base de dados quem é a pessoa**, com um identificador que a aplicação escreve. A base de dados acreditava em qualquer um.
- **`BYPASSRLS` para listar as empresas.** Essa conta via tudo, incluindo as tabelas que ainda não existem.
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

- **Os códigos de quem criou, mudou e apagou um rascunho ficam em `deleted_drafts` sem prazo**, mesmo depois de a pessoa sair da empresa. Ainda não decidimos quando se podem apagar.
- **Uma nota com muitas linhas sobre uma fatura já corrigida pode prender a série mais de 10 s.** Enquanto isso, ninguém emite nessa série. Para cada linha, a base de dados volta a ler todas as notas da fatura, por isso o dobro das linhas demora mais do dobro. Já era assim antes de haver validação, e abrir ou validar o rascunho dessa nota também demora. Falta tornar esses cálculos mais rápidos, sem mudar nenhum valor.
- **Programas que entram como se fossem alguém** conseguem emitir, se tiverem a palavra-passe. A base de dados não vê a diferença ([dúvida 5.10](duvidas-at.md)).
- **Quem tomar conta do programa do servidor** pode usar as sessões de quem estiver a trabalhar, e ler os documentos de todas as empresas com a conta da verificação.
- **Palavras-passe comuns.** O programa não recusa as que toda a gente usa, como o NIST pede. As listas que encontrámos vêm de fugas de dados. A coleção mais usada, a [SecLists](https://github.com/danielmiessler/SecLists), tem licença MIT, mas junta listas de outros autores sem dizer em que condições. O mínimo de 15 caracteres já afasta quase todas: das cem mil da lista do NCSC que lá está, só 331 chegam a esse tamanho.
- **Um administrador que usa ele próprio o código** que gerou para um colega. O colega nota, porque a palavra-passe dele deixa de funcionar, e `audit_log` diz quem gerou o código.
- **Impedir alguém de entrar.** Quem errar de propósito o nome de outra pessoa obriga-a a esperar até 15 minutos de cada vez. As sessões abertas continuam. O limite por endereço fica para o servidor web.
- **Muitos nomes inventados** enchem a tabela das tentativas até à limpeza do dia seguinte. Também é o servidor web que os tem de travar.
- **Mudar ou apagar um nome de entrada.** Não há como o fazer. O nome pode ser um email, que é um dado pessoal, e fica guardado mesmo depois de a pessoa sair da empresa.
- **Pessoas de antes da migração das contas** não têm nome de entrada. Quem gere a instalação convida um administrador, e ele convida as outras, sempre com outro código de utilizador. Os passos estão a seguir às [contas](#atualizar-uma-instalação-que-já-tinha-pessoas).
- **Emitir notas e exportar com a mesma pessoa** obriga-a a ser `admin`. Um `member` emite, mas não exporta, e um `reader` exporta, mas não emite.
- **Anos fiscais que não começam em janeiro.** A exportação conta sempre com o ano civil.
- **A data da operação numa nota só de IVA.** A taxa nova compara-se com a da data da fatura, mesmo que a linha da fatura tenha outra data. Numa venda a 30 de setembro de 2024, faturada na Madeira a 1 de outubro, 5% pode estar certo, e o programa pede na mesma que alguém confirme.
- **O IVA de uma oferta.** Quando dar um bem paga IVA, a linha teria preço zero e o imposto calculado sobre outro valor. O SAF-T tem um campo para isso (`TaxBase`), mas uma fatura ainda não o consegue levar. O programa só avisa.
- **Mudar a região do imposto.** Uma nota só de IVA fica na região da fatura, mesmo quando o motor aceitaria outra ([dúvida 7.9](duvidas-at.md)). Resta creditar tudo e faturar de novo, o que o programa ainda só faz [quando o que está errado é o cliente](#uma-fatura-no-lugar-de-outra).
- **Corrigir a taxa do que uma nota de débito acrescentou.** Anula-se a nota de débito, corrige-se a fatura e emite-se outra.
- **Uma fatura já paga com o cliente errado.** É um caso comum, e tem de se resolver antes de haver faturas verdadeiras. Hoje é recusada por ter recibos, e a lei não a exclui. Primeiro é preciso saber quem pagou:
  - **Pagou o cliente errado:** o dinheiro devolve-se-lhe, os recibos ficam, e a fatura nova fica por receber.
  - **Pagou o cliente certo:** anula-se cada recibo e passa-se outro sobre a fatura nova, com os dias verdadeiros dos pagamentos, na mesma transação que a nota e a fatura. Só serve se o original do recibo não tiver ficado com o cliente. Se ficou, falta a AT responder ([dúvida 5.23](duvidas-at.md)).
- **Só o cliente se corrige com uma fatura nova.** Uma data ou uma descrição errada ainda não. Uma taxa errada corrige-se com uma nota só do imposto.
- **Uma fatura com notas de débito que subiram o preço** também não pode ter outra no lugar dela, porque o programa não as sabe refazer em nome do cliente certo.
- **Unidades devolvidas por menos do que custaram** deixam um valor que não é de unidade nenhuma, e a fatura nova não o pode levar. A base de dados garante que nenhuma unidade fica mais cara do que na fatura errada. Se uma nota já tinha baixado o preço, só o programa é que vê o resto.
- **Anular ou creditar.** Um NIF errado ou uma venda que nunca existiu resolvem-se com a anulação da fatura (pontos 4 e 5), embora a AT também aceite por agora creditar tudo e faturar de novo (ponto 65). O programa não consegue saber o que aconteceu. É o ecrã que o pergunta, como diz o [contrato](contrato.md#anular-ou-corrigir).
- **Devolver uma oferta depois de tudo creditado.** Se a fatura já não tem valor, não leva mais notas de crédito, mesmo que o cliente ainda devolva uma unidade gratuita. As duas devoluções têm de ir na mesma nota ([dúvida 7.7](duvidas-at.md)).
- **Devolver pelo preço antigo.** Depois de um desconto, ainda se aceita a devolução de uma unidade pelo preço da fatura. O programa não segue o desconto de cada unidade, só garante que a soma nunca passa o valor da linha.
- **Uma migração que altere os documentos antigos é recusada.** Só os novos têm `exact_amounts`, e a restrição que o exige também vale para quem mude uma linha antiga. Quem precisar mesmo de o fazer tem de tirar a restrição e voltar a pô-la com `not valid`.
- **A soma das bases das notas pode ficar a cerca de um cêntimo da base da fatura**, mesmo depois de tudo creditado. O total dá o da fatura. A exceção são faturas de formação com notas de uma versão anterior: se elas já devolveram todas as unidades, ficam os cêntimos que arredondaram, e nenhuma nota os leva. Se uma só nota levar o resto depois de muitas anuladas, ou de muitas notas só de IVA, podem ser dezenas de cêntimos, e passou de um euro com centenas de correções de IVA ([dúvida 7.1](duvidas-at.md)). O programa não mostra essa diferença como valor por creditar.
- **Creditar tudo em faturas com mais de mil linhas de muitas unidades**, com preços que não acabam, pode deixar alguns cêntimos. Para os levar, a nota precisava de mais linhas do que as 2000 que cabem num documento.
- **Uma nota de crédito não alcança o que uma nota de débito acrescentou.** Para o corrigir, anula-se a nota de débito (7.3).
- **Descontos por período sem fatura, faturas em papel e faturas de outros programas** ainda não se podem corrigir.
- **Quem administra o servidor pode mudar tudo o que lá está**, incluindo as proteções e os registos com que a verificação compara. O que só existe nesse servidor não chega para dar por isso. Mostra-o o que já foi comunicado à AT, ou uma cópia guardada fora dele, e o programa ainda não compara com nenhum dos dois. É também assim com as anulações, que não são assinadas porque a lei só prevê assinar documentos, com o que a assinatura de uma fatura ou de um recibo não cobre, como o nome do cliente ou a forma de pagamento, e com a data em que se fecha uma série, que ainda nada no programa escreve.
- **Falta de corrente.** Os testes matam todos os processos do Postgres a meio de emissões, mas não desligam a máquina. A gravação segura no disco depende do Postgres e do disco.
- **Registar o que se devolveu ao cliente.** O programa diz quanto há a devolver, mas não sabe se já foi devolvido.
- **Cópias de segurança e recuperação** (Despacho, 2.5 e 3.1.2). As cópias e a reposição estão em [servidor-http.md](servidor-http.md#repor-uma-cópia), e o que falta para recuperar documentos [acima](#recuperar-uma-fatura-que-a-cópia-perdeu).
