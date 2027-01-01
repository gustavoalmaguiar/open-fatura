# O programa que responde aos ecrãs

> [!CAUTION]
> **Este guia é só para desenvolver o programa, com dados inventados. Nenhuma empresa pode usar o que se instala assim, nem em formação**, porque nada do que se descarrega daqui está certificado pela AT. **Os documentos que fizeres não são faturas.** O que a AT respondeu está em [dúvidas 2.2 e 6.1](duvidas-at.md).

Está em [`servidor/http`](../servidor/http/src/app.rs) e chama-se `open-fatura`. Recebe os pedidos do [contrato](contrato.md) e serve os ficheiros dos ecrãs. Deixa entrar as pessoas, deixa os administradores gerir quem está na empresa e os dados dela, grava clientes, artigos e rascunhos, mostra os documentos, faz os PDF, e passa, lista e anula recibos. **Nenhuma versão emite ainda**, porque nenhuma diz [quem a produz](#quem-produz-o-programa). O que falta está [no fim](#o-que-falta-ligar).

## Experimentar

**Só para desenvolver, com dados inventados: não serve a nenhuma empresa, nem para formação.** O programa não está certificado pela AT e não emite nada. **Com estes passos crias a primeira empresa e o administrador dela entra, e não mais longe:** os pedidos fazem-se com o `curl`. Para experimentar no browser, há [um comando que liga tudo](#os-ecrãs). Para ver uma fatura de formação, segue depois [estes passos](#emitir-uma-fatura-de-formação).

**Antes de começar**, precisas de Linux ou macOS e disto:

- **Git e um compilador de C.** Em macOS, `xcode-select --install` traz os dois. Em Debian e Ubuntu:

  ```sh
  sudo apt update
  sudo apt install git curl build-essential
  ```

- **[Rust](https://rust-lang.org/tools/install/)**, pelo `rustup`, que descarrega sozinho a versão certa. O comando oficial é `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`. Quando acabar, fecha este terminal e abre outro: só um novo encontra o `cargo`.
- **Postgres 18.** O Debian e o Ubuntu podem trazer outra versão. O [repositório oficial](https://www.postgresql.org/download/linux/debian/) tem a 18:

  ```sh
  sudo apt install postgresql-common
  sudo /usr/share/postgresql-common/pgdg/apt.postgresql.org.sh
  sudo apt install postgresql-18
  ```

  Se já tiveres outra versão instalada, mesmo parada, a 18 fica [na porta livre a seguir à 5432](https://manpages.ubuntu.com/manpages/noble/en/man1/pg_createcluster.1.html), que o `pg_lsclusters` mostra. Se for a 5433, junta `-p 5433` ao `psql`, e usa-a também no `~/.pgpass`, no passo 3, e em `OPEN_FATURA_DATABASE`, que se define **nos passos 5 e 8**: `postgres://localhost:5433/open_fatura`.

  Em macOS, `brew install postgresql@18` e `brew services start postgresql@18`. Os programas dele ficam em `$(brew --prefix postgresql@18)/bin`, que tens de juntar ao `PATH`.

**O espaço que as faturas ocupam.** Uma fatura de 4 linhas são cerca de 3,5 KB na base de dados. Destes, 1,5 KB são [o que o papel diz](base-de-dados.md#imprimir-um-documento), que se guarda para a 2.ª via sair igual. Com 100 mil faturas por ano, são 350 MB por ano, fora os recibos, as cópias e o que o Postgres precisa para trabalhar. Os documentos nunca se apagam sozinhos. Medido a 30 de dezembro de 2026.

**Todos os comandos correm na pasta do código.** O que é teu, como a chave e as palavras-passe, fica fora dela, em `~/open-fatura-dados`.

1. Obtém o código e compila o `open-fatura` e os dois programas de que ele precisa, o que assina e o que faz os PDF. Os dois são [só para testes](assinar-e-imprimir.md#os-programas-só-para-testes). Da primeira vez, demora alguns minutos:

   ```sh
   git clone https://github.com/gustavoalmaguiar/open-fatura
   cd open-fatura
   cargo build --locked --profile servidor -p open-fatura-servidor-http
   cargo build --locked -p open-fatura-testes
   ```

2. Cria as contas, como administrador do Postgres 18. Em macOS, com o Homebrew, o administrador é a tua conta: tira o `sudo -u postgres` das duas linhas. A base de dados de cada empresa cria-se sozinha, no passo 5.

   ```sh
   sudo -u postgres psql -v ON_ERROR_STOP=1 -d postgres < servidor/setup.sql
   sudo -u postgres psql -d postgres
   ```

   As contas nascem sem palavra-passe, e o Postgres costuma exigir uma. No `psql` que ficou aberto, escolhe uma para cada conta. Ele pergunta-as sem as mostrar:

   ```text
   \password open_fatura_owner
   \password open_fatura_app
   \password open_fatura_checks
   \q
   ```

3. Escreve as mesmas num [ficheiro de palavras-passe do Postgres](https://www.postgresql.org/docs/18/libpq-pgpass.html), por exemplo `~/.pgpass`. Cada linha tem a máquina, a porta, a base de dados, a conta e a palavra-passe. A máquina escreve-se como em `OPEN_FATURA_DATABASE`: `localhost` e `127.0.0.1` não são iguais. O `*` serve para a base de dados de qualquer empresa. Se a palavra-passe tiver `:` ou `\`, põe `\` antes:

   ```text
   localhost:5432:*:open_fatura_owner:<palavra-passe>
   localhost:5432:*:open_fatura_app:<palavra-passe>
   localhost:5432:*:open_fatura_checks:<palavra-passe>
   ```

   Só o dono o pode ler. De outra forma, em Linux, o programa ignora-o:

   ```sh
   chmod 600 ~/.pgpass
   ```

4. Cria a pasta para o que é teu, onde só tu entras:

   ```sh
   mkdir -m 700 ~/open-fatura-dados ~/open-fatura-dados/chaves
   ```

   Noutro terminal, também na pasta do código, deixa a correr o programa que assina. O último valor é o **socket**: um ficheiro por onde dois programas da mesma máquina falam um com o outro.

   ```sh
   target/debug/open-fatura-assinatura-de-teste ~/open-fatura-dados/chaves ~/open-fatura-dados/socket
   ```

   Ao arrancar, faz uma chave que só existe enquanto corre, e deixa a parte pública em `chaves/1.txt`. **Se o parares e o arrancares outra vez, faz outra, com o número a seguir**, e tens de reiniciar também o `open-fatura`, que só lê as chaves ao arrancar.

   Para desenvolver, os dois programas correm com a tua conta. Com faturas reais, que [só prevemos no alojamento de quem produz o programa](duvidas-at.md), o de assinatura tem uma conta do sistema só dele. A pasta da chave é dessa conta, com permissões `700`, e o socket fica noutra pasta, onde também entra o grupo do `open-fatura`. Quem conseguir abrir o socket consegue assinar documentos.

5. No primeiro terminal, cria uma empresa inventada, com o NIF de exemplo `599999993`. O comando faz as perguntas, mostra um resumo e só depois de confirmares cria a base de dados dela, com as tabelas:

   ```sh
   export PGPASSFILE=~/.pgpass
   export OPEN_FATURA_DATABASE=postgres://localhost/open_fatura
   export OPEN_FATURA_COMPANIES=~/open-fatura-dados/empresas
   target/servidor/open-fatura create-company
   ```

   No fim, aparece um código que serve uma vez, durante 72 horas. Entrega-o ao administrador, para o passo 7.

6. Define as outras variáveis e arranca:

   ```sh
   export OPEN_FATURA_ORIGIN=http://localhost:8080
   export OPEN_FATURA_SIGNING=~/open-fatura-dados/socket
   export OPEN_FATURA_PRINTING=target/debug/open-fatura-impressao-de-teste
   export OPEN_FATURA_KEYS=~/open-fatura-dados/chaves
   target/servidor/open-fatura serve
   ```

   Está pronto quando escrever `ready at 127.0.0.1:8080`, e `curl -i http://localhost:8080/health` responde `200`.

7. Com [os ecrãs](#os-ecrãs), o administrador faz isto no browser. Aqui faz-se com o `curl`. Noutro terminal, também na pasta do código, corre estes dois comandos, um de cada vez. O primeiro espera pelo código e o segundo pela palavra-passe, que não aparece no ecrã nem fica no histórico do terminal. Ela precisa de pelo menos 15 caracteres e, só por causa destes comandos, não pode ter `"` nem `\`:

   ```sh
   read -r CODIGO
   read -rs PALAVRA
   ```

   O `create-company` mostrou também o endereço onde se usa o código, `/empresas/…/codigo`. Abre-se no browser quando há [ecrãs](#os-ecrãs), que este guia não instala. O que se usa aqui tem o mesmo identificador:

   ```sh
   EMPRESA=http://localhost:8080/app/companies/<identificador da empresa>
   ```

   Usa o código, que só serve uma vez:

   ```sh
   printf '{"action": "join", "code": "%s", "login": "rita", "password": "%s"}' "$CODIGO" "$PALAVRA" |
     curl -H 'Origin: http://localhost:8080' -H 'Content-Type: application/json' --data @- $EMPRESA/codes/redeem
   ```

   Depois entra. O `curl` guarda a sessão num ficheiro, como o browser guarda o cookie:

   ```sh
   touch ~/open-fatura-dados/sessao && chmod 600 ~/open-fatura-dados/sessao
   printf '{"login": "rita", "password": "%s"}' "$PALAVRA" |
     curl -c ~/open-fatura-dados/sessao -H 'Origin: http://localhost:8080' -H 'Content-Type: application/json' --data @- $EMPRESA/session
   unset PALAVRA CODIGO
   ```

   Está certo se este pedido mostrar a empresa:

   ```sh
   curl -b ~/open-fatura-dados/sessao http://localhost:8080/app/sessions
   ```

8. Cria uma série de formação, sem a qual não se emite nada:

   ```sh
   export PGPASSFILE=~/.pgpass
   export OPEN_FATURA_DATABASE=postgres://localhost/open_fatura
   target/servidor/open-fatura create-series
   ```

   O código da série, como `FORM2026`, não se pode repetir na mesma empresa para o mesmo tipo de documento. Cada série é de um só tipo de documento. Para corrigir faturas é preciso outra, de notas de crédito (`NC`), e para passar recibos uma de recibos (`RG`).

| Variável | O que é |
|---|---|
| `OPEN_FATURA_ORIGIN` | O endereço que as pessoas abrem, como `https://faturas.exemplo.pt`. Obrigatório. Sem HTTPS, só aceita `http://localhost` |
| `OPEN_FATURA_LISTEN` | Onde espera pelos pedidos. Se faltar, `127.0.0.1:8080` |
| `OPEN_FATURA_SCREENS` | A pasta com os ecrãs. Se faltar, não os serve |
| `OPEN_FATURA_DATABASE` | Onde está o Postgres, e como começa o nome das bases de dados, uma por empresa: `postgres://localhost/open_fatura`. Obrigatória. O nome só pode ter letras minúsculas sem acentos, algarismos e `_`. É a única de que os outros comandos precisam, menos o `recover-keys` e o `use-restored-copy`, que também usam `OPEN_FATURA_KEYS`. Usa `localhost`, mesmo que o Postgres esteja na mesma máquina: [a razão](#ligar-ao-postgres-por-um-socket) |
| `OPEN_FATURA_SIGNING` | O socket do programa de assinatura. Obrigatória |
| `OPEN_FATURA_PRINTING` | O programa que faz os PDF. Obrigatória |
| `OPEN_FATURA_KEYS` | A pasta com as chaves públicas, cada uma com o número da versão, como `1.txt`. Obrigatória. Guarda também as antigas, que ainda conferem os documentos que assinaram. Uma chave nova tem sempre um [número novo](#mudar-de-chave). **Guarda uma cópia desta pasta**, fora do servidor, com as da base de dados: sem ela, [recuperá-la](#recuperar-as-chaves-públicas) dá mais trabalho |
| `OPEN_FATURA_COMPANIES` | O ficheiro que diz que empresas deve haver, com o identificador de cada uma. O `create-company` cria-o e junta-as, e o `serve` só o lê. É igual para os dois. Se faltar, tudo funciona, mas [ninguém dá por uma base de dados que desapareça](#uma-empresa-que-desaparece) com o programa parado |
| `OPEN_FATURA_CONTACT_NAME`, `OPEN_FATURA_CONTACT_EMAIL` e `OPEN_FATURA_CONTACT_PHONE` | [Com quem falar](#com-quem-falar) quando o programa não chega. São facultativas, e pode haver só uma |

Uma variável começada por `OPEN_FATURA_` que o programa não conheça é recusada, para um engano no nome não passar em silêncio. Só não contam as que o [Kubernetes cria](https://kubernetes.io/docs/concepts/services-networking/service/#environment-variables) para um serviço chamado `open-fatura`, como `OPEN_FATURA_PORT=tcp://10.0.0.11:80`. Se houver outros serviços com nomes começados por `open-fatura-`, põe [`enableServiceLinks: false`](https://kubernetes.io/docs/tutorials/services/connect-applications-service/#accessing-the-service) no pod, e ele deixa de as criar.

**As palavras-passe da base de dados** não entram na configuração. Ficam no ficheiro do passo 3, e `PGPASSFILE` diz onde está. [Cada comando usa a sua conta](#os-comandos-de-quem-instala). A de `open_fatura_owner` não serve ao `serve`: tira essa linha do ficheiro que ele lê, e guarda-a noutro, só para quem gere a instalação. **A ligação não é cifrada:** se o Postgres estiver noutra máquina, usa uma rede privada ou um túnel. Essa máquina também tem de ser Linux ou macOS: o Postgres em Windows recusa [uma opção](https://www.postgresql.org/docs/18/runtime-config-connection.html#GUC-CLIENT-CONNECTION-CHECK-INTERVAL) de que o programa precisa.

### Com quem falar

Quem se esquece da palavra-passe, ou encontra a empresa parada, lê que deve falar com quem gere o programa. Diz aqui quem é:

| Variável | O que aceita |
|---|---|
| `OPEN_FATURA_CONTACT_NAME` | Um nome com 60 letras ou menos, e não só com sinais, como `Apoio da Empresa de Exemplo` |
| `OPEN_FATURA_CONTACT_EMAIL` | Um só email, como `apoio@exemplo.pt`, com letras sem acentos, algarismos, ponto, `_`, `+` e `-` |
| `OPEN_FATURA_CONTACT_PHONE` | Um só número, como `+351 200 000 000`, com algarismos e um espaço entre eles |

- **Qualquer pessoa que abra o endereço o vê, sem entrar.** Usa um email e um telefone da equipa, e não os pessoais de alguém.
- **Por isso, também qualquer pessoa te pode escrever a pedir um código.** Antes de o dares, confirma por outro meio em que confies que é mesmo quem diz ser. O nome, o NIF da empresa e a pressa não provam nada.
- **É o mesmo para todas as empresas** desta instalação.
- **Um valor errado, ou vazio, não deixa o programa arrancar.** Os outros comandos também o recusam. Para não haver contacto, retira a variável.
- **Para o mudar, reinicia o programa.** O browser guarda o antigo até 5 minutos, e uma página já aberta fica com ele até ser recarregada.

O programa dá-o em [`getInstallation`](contrato.md#com-quem-falar). A resposta fica feita ao arrancar, e não ocupa nenhum dos lugares dos outros pedidos nem aparece nos registos. Só precisa de uma ligação livre, como os ecrãs.

### Os comandos de quem instala

| Comando | O que faz | Conta |
|---|---|---|
| `serve` | Responde aos ecrãs | `open_fatura_app` e `open_fatura_checks` |
| `migrate` | Atualiza as tabelas de todas as empresas. Se uma falhar, as outras seguem | `open_fatura_owner` |
| `try-update` | [Experimenta esta versão em cópias das empresas](#experimentar-uma-versão), antes de a instalares | `open_fatura_owner` e `open_fatura_checks` |
| `create-company` | Cria uma empresa, com uma base de dados só para ela, e dá o código do primeiro administrador | `open_fatura_owner` |
| `invite-administrator` | Dá o código de outro administrador, ou outro código a quem perdeu o primeiro | `open_fatura_owner` |
| `create-series` | Cria uma série de formação. Um administrador da empresa também a pode criar, sem este comando ([`createSeries`](contrato.md#criar-uma-série)) | `open_fatura_owner` |
| `reset-access` | Repõe o acesso de quem se esqueceu da palavra-passe, ou se outra pessoa a souber. A antiga deixa logo de servir | `open_fatura_owner` |
| `expire-password` | Termina as sessões de alguém, que tem de mudar a palavra-passe quando voltar a entrar | `open_fatura_owner` |
| `use-restored-copy` | [Põe a uso uma base de dados reposta de uma cópia](#repor-uma-cópia), com séries novas | `open_fatura_owner` e `open_fatura_checks` |
| `recover-keys` | [Recupera as chaves públicas](#recuperar-as-chaves-públicas) que faltam em `OPEN_FATURA_KEYS` | `open_fatura_checks` |
| `list-companies` | Mostra as empresas, quem lá trabalha, com que nome entra, e as que estão paradas, com os documentos alterados | `open_fatura_owner` |
| `describe-stopped-company` | [Escreve num ficheiro o que se encontrou](#descrever-uma-empresa-parada) numa empresa parada, para quem produz o programa. Só lê | `open_fatura_owner` e `open_fatura_checks` |

- **Ninguém pede nem mostra uma palavra-passe.** Um código aparece uma só vez, e só num terminal. Nada disto se escreve nos argumentos, que qualquer pessoa na mesma máquina consegue ver.
- **O NIF não se corrige depois**, nem o código de utilizador. Se o último algarismo do NIF não for o esperado, o comando avisa antes de continuar.
- **Uma empresa é sempre inventada, e só serve para desenvolver.** Os documentos não são faturas, e nenhuma empresa verdadeira pode usar o programa, nem em formação ([dúvida 6.1](duvidas-at.md)).
- **Todas as séries são de formação**, até o programa estar certificado. Uma série não se apaga nem muda, e o código nunca se repete na mesma empresa para o mesmo tipo de documento, nem noutro programa ([Despacho n.º 8632/2014](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Despacho_n%C2%BA_8632_2014_03_07.pdf), 1.8). Uma empresa inventada não tem outros programas, por isso o comando só confere as séries deste. Por agora, só há faturas (`FT`), faturas-recibo (`FR`), notas de crédito (`NC`), notas de débito (`ND`) e recibos (`RG`). Um administrador também as [cria no ecrã](contrato.md#criar-uma-série), onde faltarem. As de IVA de caixa, e uma segunda série do mesmo tipo, só se criam com este comando.
- **Não comuniques nenhuma série à AT.** Antes do certificado não comunicamos nenhuma, nem de formação. É escolha nossa, porque as empresas são inventadas: a AT manda comunicar também as de formação, e não nos disse se isso vale antes do certificado ([dúvida 6.2](duvidas-at.md)). O ATCUD leva o código que a AT dá ao comunicar. Em vez dele, o programa põe um que começa por `FORMACAO`, para ninguém o tomar por um da AT, e não aceita outro.
- **Antes de `reset-access`, confirma por um meio em que confies que é mesmo a pessoa que o pede.** O que ele não resolve está em [base-de-dados.md](base-de-dados.md#entrar).

**Se a resposta se perder, corre o comando outra vez.** `create-company` não cria uma segunda empresa com o mesmo NIF: diz qual já existe. Se parou depois de criar a base de dados, com ou sem tabelas, acaba essa. Se houver uma base que não se consegue ler, não cria nenhuma empresa, porque ela pode já ter esse NIF. Se o que se perdeu foi o código, `invite-administrator`, com o mesmo código de utilizador, dá outro, e o anterior deixa de servir. `reset-access` também dá um código novo no lugar do anterior. `create-series` diz que a série já existe, e `expire-password` pode repetir-se sem mudar nada.

**Como acabam:** com `0` se ficou feito, `1` se falhou, `2` se o comando está mal escrito, `3` se a empresa ou a série já existe, ou se a empresa a descrever não está parada, e então não fazem nada, e `4` se ficou feito, mas depois não foi possível guardar o código, escrever no ecrã ou juntar a empresa ao ficheiro de `OPEN_FATURA_COMPANIES`. No `reopen-company`, `4` quer dizer que a empresa continua parada, ou que não se conseguiu ver. Com `4`, lê o que diz antes de repetir: outro `reset-access` faz o código anterior deixar de servir. `list-companies --json` escreve a lista para outro programa a ler. Os caracteres que não se veem, ou que mudam a direção do texto, vão como `\u202e`. O `try-update` acaba ainda com `5` se a versão [não se deve instalar](#experimentar-uma-versão).

**Sem ninguém a responder**, as respostas vão num ficheiro JSON e o código fica noutro, que o comando cria e só o dono lê:

```sh
open-fatura create-company --from empresa.json --yes --code-file codigo
```

```json
{
  "nif": "599999993",
  "name": "Empresa de Exemplo",
  "address": "Rua do Exemplo, 1",
  "city": "Lisboa",
  "postal_code": "1000-001",
  "time_zone": "Europe/Lisbon",
  "kind": "sole_trader",
  "administrator": {"user_code": "rita", "name": "Rita Exemplo"}
}
```

`time_zone` é `Europe/Lisbon`, `Atlantic/Madeira` ou `Atlantic/Azores`. `kind` é o tipo de empresa: `sole_trader` em nome individual, `limited_by_quotas` numa "Lda.", `limited_by_shares` numa "S.A.", `general_partnership`, `limited_partnership`, `partnership_by_shares`, `individual_establishment`, `cooperative`, `foreign_branch` ou `other_entity`. Um administrador pode mudá-lo, e é ele que preenche [o resto](contrato.md#dados-da-empresa). **Um ficheiro escrito para uma versão anterior não tem `kind`, e já não serve:** junta-o antes de correr o comando. Sem ele, nada é criado, e a resposta diz que falta o tipo de empresa. Para `invite-administrator`, o ficheiro tem `company`, com o NIF ou o identificador, e `administrator`. Para `reset-access` e `expire-password`, tem `login` e, se esse nome entrar em mais do que uma empresa, `company`: são contas diferentes, cada uma com a sua palavra-passe. Para `create-series`, tem `company`, `kind`, `code` e, se for preciso, `cash_vat`, que é `true` numa série do regime de IVA de caixa. Uma série de recibos (`RG`) não pode ser desse regime, porque ainda não há recibos com o IVA separado.

| Momento | Caso | O que acontece |
|---|---|---|
| Começa | Falta a conta, a palavra-passe dela ou as tabelas | Pára antes das perguntas, e diz o que fazer |
| Começa | Não há um terminal, e falta o ficheiro ou `--yes` | Pára, e diz a opção que falta |
| Começa | O que se escreve vai para um ficheiro ou para os registos | Não dá o código sem `--code-file` |
| Pergunta | Uma resposta errada | Diz porquê e pergunta outra vez |
| Lê o ficheiro | Vários campos errados | Diz todos de uma vez, sem repetir o que lá estava |
| Confirma | Outra coisa que não `sim`, ou Ctrl-C | Nada foi feito |
| Grava | O ficheiro para o código já existe, ou não se consegue criar | Nada foi feito. Se estiver vazio, de um Ctrl-C depois de confirmar, diz que se pode apagar, depois de confirmar que nenhum outro comando está a correr |
| Grava | Duas pessoas criam a mesma empresa ao mesmo tempo | Só fica uma |
| Grava | A série já existe, aberta ou fechada, mesmo com maiúsculas diferentes | Não cria outra |
| Grava | A ligação cai a meio | Diz que não se sabe, e o que fazer |
| Entrega | O ecrã desaparece depois de gravar, como com `\| head` | O código já está no ficheiro. Diz o que ficou feito e, sem ficheiro, como pedir outro código. Acaba com `4` |
| Entrega | O código perde-se ou passa do prazo | Outro comando dá outro, e o anterior deixa de servir |

### Descrever uma empresa parada

Quem produz o programa tem de dizer o que aconteceu, e não vê a tua base de dados. `describe-stopped-company` pergunta a empresa e onde escrever, confere outra vez todos os documentos e escreve um ficheiro JSON, que só o dono lê. Precisa de `OPEN_FATURA_KEYS`. Não muda nada na base de dados: se encontrar uma diferença que ainda não estava gravada, di-lo no ficheiro e no ecrã, e é a verificação diária que a grava. Sem ninguém a responder, `--from` leva um ficheiro com `company` e `file`, e não há `--yes`, porque não há nada a confirmar.

| O que leva | Em |
|---|---|
| A versão do formato, a do programa, a última migração das tabelas e a última que este programa conhece | `format`, `program`, `tables`, `known_tables` |
| O NIF e o identificador da empresa, e a hora em que se escreveu, em UTC | `nif`, `company`, `at` |
| Cada paragem por resolver, com o que a verificação escreveu. Das outras, só as datas | `open`, `closed` |
| O que esta versão encontra agora, se já estava gravado e se a conferência chegou ao fim | `check` |
| De cada documento nomeado: o número, a data, a hora, a versão da chave, se está completo e quantos campos tem que esta versão não conhece | `documents` |
| De cada série: o tipo e o código com que foi criada, se está fechada, o último número, quantos documentos tem e a última assinatura, se a chave a confere com o que lá está. Se não, diz em vez dela que não confere, que falta a chave ou que o documento não se consegue ler | `series` |
| Se cada chave pública é a que a base de dados conhece, e quando se repôs uma cópia | `keys`, `restorations` |
| O que não se conseguiu ler, por exemplo num disco estragado: as tabelas, e as partes da conferência que não chegaram ao fim. Se houver alguma coisa aqui, a conferência não está completa | `unread` |
| As tabelas que ninguém viu, porque a conta que confere os documentos não as pode ler, como a dos clientes | `not_seen` |
| Se houver tabelas que não são do programa, só quantas dessas não se leram ou não se viram. O nome delas não vai | `other_tables` |

- **Não é o relato técnico que a lei pede.** Esse é quem produz o programa que o faz, e o ficheiro serve para ele o poder fazer. A empresa continua parada, e o ecrã diz o que há [entretanto](#sem-ninguém-pedir).
- **Não leva nada dos clientes,** nem valores, artigos, motivos ou nomes de pessoas. Também não leva o nome da empresa.
- **Só sai o que o programa escreve.** Um texto que não seja uma frase da verificação, ou um código que não seja aquele com que a série foi criada, vai a `null`. De um texto, ficam os números dos documentos que ele nomeia.
- **O NIF de quem trabalha em nome individual é um dado dessa pessoa.** Entrega o ficheiro só a quem mantém o programa, por um meio em que confies, e guarda-o com a cópia da base de dados. **Nunca o ponhas num issue,** nem noutro sítio público.
- **Uma assinatura que não confere não diz de quem é a culpa.** Pode ser desse documento, do anterior, cuja assinatura entra na dele, ou da chave que está na pasta.
- **"Completa" só fala do que essa conta vê.** Uma tabela de `not_seen` também se pode ter estragado, e a descrição não o sabe.
- **Uma tabela em `unread` pode estar boa,** e o estrago ser só de um índice dela. Vê-se numa cópia, com `reindex table <tabela>`: se depois disso a tabela se ler, era o índice.
- **Só vem a primeira diferença de cada série,** como na verificação diária. Pode haver outras depois dela.
- **Se as tabelas forem mais novas do que este programa,** ou um documento tiver campos que ele não conhece, uma versão mais nova escreveu nesta base de dados. O ecrã di-lo, e pede que se corra o comando com essa versão: o que esta dá por alterado pode estar certo.

### Reabrir uma empresa parada

`reopen-company` deixa a empresa voltar a emitir, com o relato que quem produz o programa assinou. **Por agora recusa todos os relatos:** esta versão ainda não tem a chave de quem os assina, e di-lo antes de perguntar o que quer que seja.

Por esta ordem:

1. Guarda uma cópia da base de dados como está.
2. Corre o [`describe-stopped-company`](#descrever-uma-empresa-parada) e envia o ficheiro a quem produz o programa.
3. Espera pelo relato assinado. Entretanto, a empresa tem [outros meios de faturar](#sem-ninguém-pedir).
4. Corre o `reopen-company` com esse relato.
5. Cria séries novas, com o `create-series`, e diz à empresa que já pode emitir.

Pergunta a empresa, o ficheiro com o relato e quem o está a fazer, mostra o que o relato diz e pede confirmação. Precisa de `OPEN_FATURA_KEYS`. Com `--from`, as respostas são `company`, `report` e `done_by`.

| Confere | Se não for assim |
|---|---|
| Que o relato foi assinado por quem produz o programa, e que é desta empresa | Nada muda |
| Que responde a todas as paragens por resolver, e só a elas | Nada muda |
| Que `series` e `restorations` ainda são o que está na [descrição](#descrever-uma-empresa-parada) a que ele responde | Nada muda. Descreve-a outra vez |
| Todos os documentos, como na verificação diária | Nada muda enquanto houver uma diferença, ou uma parte que não se consiga conferir |

Se estiver tudo certo, guarda o relato em `failure_reports`, fecha as paragens com ele e encerra todas as séries em uso. Acontece tudo, ou nada.

- **As séries antigas não voltam a abrir.** Cria outras com `create-series`. O Despacho n.º 8632/2014 manda-o fazer depois de um erro do programa, ao repor uma cópia (2.5.1). Fazê-lo também aqui, onde não se repõe nenhuma, é a leitura mais estrita.
- **O que é da lei e o que é nosso.** A lei impede a "continuação da utilização do sistema" até o produtor "produzir relato técnico" ([Decreto-Lei n.º 28/2019](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto_Lei_28_2019.pdf), artigo 11.º, n.º 2, alínea c)). Lemos que chega parar a emissão e as anulações, e que os documentos se podem continuar a ver. Também lemos que se retoma com o relato feito, sem esperar por uma resposta da AT, e isso falta [ela confirmar](duvidas-at.md) (4.10). A assinatura do relato e conferir tudo outra vez são escolhas nossas.
- **Se a resposta se perder,** corre-o outra vez. Se já estiver feito, di-lo e acaba com `3`.
- **Se a empresa tiver parado também por outra diferença,** continua parada. O comando di-lo e acaba com `4`, mesmo que o relato tenha ficado guardado.
- **Enquanto confere, ninguém emite nessa empresa.** Quem lê documentos ou escreve rascunhos não espera. Quem convida ou muda pessoas, ou muda os dados da empresa, como o email, pode ter de esperar, ou de tentar outra vez. Com 100 mil documentos, levou 11 segundos a 30 de dezembro de 2026, num MacBook com M5 Pro ocupado (carga entre 15 e 24). Se a ligação cair, ou se passar de 30 minutos, larga tudo e a empresa fica parada como estava.
- **Um segundo relato sobre as mesmas paragens** junta-se ao primeiro. Não fecha nem abre nada.
- **O relato que se envia à AT não vai no ficheiro.** O que se assina diz o número que a AT lhe deu, o SHA-256 dele e a causa. Cada empresa tem a sua assinatura, para nenhuma base de dados guardar o NIF de outra.
- **O programa não guarda o relato inteiro,** só o que se assinou. Pede uma cópia do relato a quem produz o programa e guarda-a com a da base de dados. O SHA-256 mostra se é o mesmo que se enviou.
- **Quem faz o relato é o produtor,** [e quem instala não o pode fazer por ele](#sem-ninguém-pedir). As chaves que o conferem vêm com o programa, e não há nenhuma variável para elas.

### Outra empresa

`create-company` cria outra base de dados, com `open_fatura_` e 32 algarismos ao acaso por nome. O programa só conhece as que têm esse nome ou exatamente `open_fatura`, e que são da conta `open_fatura_owner`. Está em `list-companies`. O `serve` serve todas, e encontra uma nova em cerca de um minuto, sem reiniciar. Pode demorar dois, se houver outra base que não responde. Não há um limite de empresas, mas cada uma tem:

- **A sua entrada.** O mesmo nome em duas empresas são duas contas, com duas palavras-passe. A AT exige autenticação em cada empresa, e [é assim que a lemos](duvidas-at.md) (4.4). Quem não souber o endereço da empresa entra com o NIF dela.
- **As suas ligações:** até 4, que se fecham ao fim de um minuto sem uso. Só 9 empresas têm ligações ao mesmo tempo. Se for preciso, fecham-se as da que está parada há mais tempo. No total, com o que serve para ver várias empresas de uma vez e com a verificação diária, o `serve` usa até 52 ligações, e mais 24 enquanto confere bases novas ou avariadas, até oito de cada vez. O Postgres aceita 100. Se uma tabela estiver bloqueada, as ligações de que o programa desistiu fecham-se em poucos segundos, e não tiram o lugar às outras empresas. Se for a rede a falhar, pode levar minuto e meio. Se arrancares uma versão nova com a antiga ainda a correr e muitas empresas em uso, sobe o [`max_connections`](https://www.postgresql.org/docs/18/runtime-config-connection.html#GUC-MAX-CONNECTIONS) para 200.
- **Os seus problemas.** Uma base que não se consiga usar só pára a sua empresa. Os registos dizem qual é e porquê, e o programa volta a tentar a cada minuto. Só não arranca se nenhuma servir. As chaves públicas só se leem ao arrancar: depois de mexer nelas, reinicia o programa.
- **O seu tempo no arranque.** O `serve` confere todas antes de aceitar pedidos. Num MacBook com M5 Pro, ocupado com outras coisas, 100 empresas sem documentos demoraram 1 segundo e 1000 demoraram 22.

**Uma empresa que só responde `try_again`**, com as outras a trabalhar, pode ter uma tabela bloqueada por alguém ligado ao Postgres. Os registos falam de dados a mudar ou de demasiadas pessoas ao mesmo tempo. Como administrador, na base de dados dela, vê quem é:

```sql
select a.pid, a.usename, a.state, a.wait_event, a.query from pg_stat_activity a
    where a.pid in (select unnest(pg_blocking_pids(b.pid)) from pg_stat_activity b);
```

Se não for um `migrate` a correr, `select pg_terminate_backend(<pid>);` desbloqueia-a. O que essa ligação não tinha gravado perde-se. Não o faças se o `wait_event` dela for `SyncRep`: está à espera [da outra máquina](#guardar-tudo-noutra-máquina).

**A mesma empresa em duas bases não abre em nenhuma**, com o mesmo identificador ou com o mesmo NIF. Uma delas é uma cópia, e com a errada os números repetiam-se. Muda o nome à cópia, para um que não comece por `open_fatura`, e a outra volta a abrir em menos de um minuto. Enquanto uma das bases nunca se conseguir ler, o programa não sabe de quem é, e por isso não consegue avisar que é uma cópia.

**Para começar de novo com a mesma empresa inventada**, por exemplo se ela parou ou para a compilação de experiências, usa outro começo de nome, como `postgres://localhost/experiencias`, em todos os comandos, e outro ficheiro em `OPEN_FATURA_COMPANIES`. Com o mesmo, cada instalação dava por perdidas as empresas da outra. Conta como outra instalação, e não vê a primeira. Por isso, **o programa só impede o mesmo NIF em duas bases com o mesmo começo de nome, no mesmo servidor Postgres**.

**Quem já tinha uma instalação** corre outra vez o `servidor/setup.sql`, que deixa a conta `open_fatura_owner` criar bases de dados, e põe `*` no lugar da base de dados em todas as linhas do ficheiro de palavras-passe. A base que já tinha continua a servir. **Se tinhas em `OPEN_FATURA_DATABASE` o nome completo de uma base**, para escolher que empresa o `serve` servia, volta a pôr só `open_fatura`: com o nome completo, as outras empresas não abrem. Uma com mais do que uma empresa, ou com recibos de antes de serem assinados, não se atualiza: o `migrate` diz o que fazer e não apaga nada.

### Uma empresa que desaparece

Uma base de dados apagada, ou que ficou para trás ao mudar de máquina, não deixa sinal nenhum no Postgres. Por isso, a lista das empresas que deve haver está fora dele, em `OPEN_FATURA_COMPANIES`: um ficheiro de texto com um identificador por linha, sem nomes nem NIF. A seguir ao identificador só pode estar `restored=`, com [as vezes que se repôs uma cópia](#repor-uma-cópia). O resto da linha é ignorado.

| Caso | O que acontece |
|---|---|
| Está no ficheiro e não há base de dados | Os registos dizem qual falta, ao arrancar e uma vez por dia, e avisam quando voltar. As outras trabalham, e quem tentar entrar nessa pelo endereço recebe `company_unavailable`. Pelo NIF, `wrong_credentials`, como sempre |
| Faltam todas | O `serve` não arranca, e diz quais são |
| Falta alguma e corres o `create-company` | Não cria nenhuma, porque a que falta pode já ter esse NIF |
| Falta alguma e corres o `list-companies` | Diz quais são. Com `--json` falha, para a lista não parecer completa |
| Há também uma base que não se consegue ler | Os registos dizem que pode ser essa. Se a base só estiver ocupada, só o dizem ao fim de um dia seguido sem reiniciar o `serve`. **Não reponhas nenhuma cópia antes de saber:** com a original e a cópia, a empresa não abre em nenhuma |
| Está na base de dados e não no ficheiro | Trabalha como as outras. Os registos pedem que juntes a linha, com o identificador já escrito |
| O ficheiro não existe, não responde ou tem uma linha estragada | Os registos dizem-no, e todas trabalham |

**Quando faltar uma:**

1. Se mudou de nome, põe-lhe o de antes. Nada se perdeu. Se ficou noutro servidor, trazê-la com o `pg_dump` conta como [repor uma cópia](#repor-uma-cópia).
2. Se só houver uma cópia, [põe-na a uso com o comando](#repor-uma-cópia). A empresa continua com séries novas.
3. Se a apagaste ou puseste de lado de propósito, tira a linha dela do ficheiro. O aviso acaba em cerca de um minuto.

**Numa instalação que já existia,** cria primeiro o ficheiro vazio, com `touch`, e reinicia o `serve`: os registos dizem que linhas lhe faltam. Quem corre o `create-company` tem de poder escrever nele, e quem corre o `serve` só precisa de o ler. Se o `create-company` não conseguir juntar a empresa, diz a linha que falta e acaba com `4`.

**Guarda uma cópia deste ficheiro com as da base de dados**, e outra do que diz o `list-companies`. É ela que liga cada identificador ao NIF e ao nome da base de dados, e quando uma falta já não aparece lá.

### Guardar tudo noutra máquina

Uma cópia feita de noite perde as faturas do dia. O Postgres sabe fazer melhor: só dá uma fatura por gravada quando outra máquina também a tem. Se o servidor arder, as faturas que alguém recebeu estão lá todas.

**O preço: se essa outra máquina parar, ninguém emite, nem anula (mesmo a repetir), nem grava, nem tira um PDF ou um SAF-T, nem envia por email até ela voltar.** Consultar continua a funcionar. Se não o quiseres pagar, salta o passo 4: perdem-se os últimos segundos, desde que o programa do passo 2 esteja a correr. Ninguém te avisa se ele parar.

**Só guarda o que está no Postgres.** Copia à parte, sempre que mudarem, as chaves, os ficheiros de configuração do programa e do Postgres, o de `OPEN_FATURA_COMPANIES` e os das palavras-passe.

A outra máquina precisa dos programas do Postgres 18, e fica com os dados de todas as empresas. Protege-a como ao servidor, e liga as duas por uma rede privada ou um túnel.

**1. No servidor**, como administrador do Postgres, cria uma conta só para isto e um lugar onde o Postgres guarda o que a outra máquina ainda não tem:

```sql
create role copia login replication;
\password copia
select pg_create_physical_replication_slot('copia', true);
```

No `pg_hba.conf`, deixa-a entrar da outra máquina, com `host replication copia <endereço dela>/32 scram-sha-256`. No `postgresql.conf`, `listen_addresses = 'localhost,<endereço do servidor na rede privada>'`. Sem o `localhost`, o programa deixa de chegar ao Postgres. Reinicia o Postgres.

**2. Na outra máquina**, cria a pasta `/copias/registo`, e no `~/.pgpass` a linha `<servidor>:5432:*:copia:<palavra-passe>`. Deixa este programa sempre a correr, com o systemd ou o launchd a arrancá-lo outra vez se parar:

```sh
pg_receivewal --synchronous --slot=copia --directory=/copias/registo \
    --dbname='host=<servidor> user=copia application_name=copia'
```

**3. Também aí, faz uma cópia inteira**, com o programa do passo 2 a correr. Repete-a todas as semanas, numa pasta nova:

```sh
pg_basebackup --checkpoint=fast --write-recovery-conf \
    --host=<servidor> --username=copia --pgdata=/copias/base-<data>
```

O `--write-recovery-conf` é o que protege quem recupera com pressa: a cópia arranca só para ler, e não emite nada até tu dizeres.

**4. No servidor, passa a esperar por ela:**

```sql
alter system set wal_sender_timeout = '10s';
alter system set synchronous_standby_names = 'copia';
select pg_reload_conf();
```

Uns segundos depois, confirma:

```sql
select application_name, sync_state from pg_stat_replication;
```

Tem de aparecer `copia` com `sync`. Se ao fim de um minuto não aparecer, desfaz com `alter system reset synchronous_standby_names` e `select pg_reload_conf()`, ou ninguém grava. O `wal_sender_timeout` faz o Postgres dar pela falta dela em 10 segundos, também quando a rede cai. Sem ele, demora um minuto.

**Quando a outra máquina pára:**

- **Quem tenta gravar recebe `second_copy_stopped`**, que manda avisar-te. Os registos dizem `Postgres waits for another machine, and it isn't there`. Os comandos de quem instala dizem o mesmo e não fazem nada. Se ela parar a meio de um, ele di-lo ao fim de uns 10 segundos e fica à espera: não o interrompas.
- **O que estava a ser gravado nesse momento** recebe `internal_error` ao fim de 10 a 20 segundos, porque ninguém sabe se fica feito. Quando a máquina voltar, o Postgres acaba-o. Repetir o mesmo pedido dá o mesmo documento. Quem não quiser esperar e passar a fatura noutro sítio pode ficar com duas.
- **Se mais de nove empresas estavam a gravar nesse momento**, as outras podem ficar esse tempo sem consultar.
- **Não reinicies o Postgres nem uses o `pg_terminate_backend`** enquanto ela não voltar. O que estava à espera ficava gravado só no servidor.
- **O disco do servidor pode encher**, porque ele guarda tudo o que ela ainda não tem. Vigia-o, e não a deixes parada durante dias.
- **Para voltar a emitir sem ela**, desfaz o passo 4. A partir daí, o que se emitir está só no servidor. Se ela não voltar, corre também `select pg_drop_replication_slot('copia')`, ou o disco continua a encher. Para a ligar outra vez, começa no `select` do passo 1, com uma pasta de registo vazia.

Com duas máquinas dessas, basta uma responder: cada uma com o seu nome e o seu lugar, e `synchronous_standby_names = 'ANY 1 (copia, copia2)'`. Escreve sempre os nomes, e nunca `*`: com ele, a cópia inteira do passo 3 também conta como a outra máquina.

**Para recuperar**, usa uma máquina com o mesmo sistema operativo, a mesma versão do Postgres e a mesma configuração, sobretudo o `max_connections`: com menos, o Postgres não arranca. O `serve` fica parado até ao fim.

1. Com o Postgres parado, põe uma cópia da última `/copias/base-<data>` no lugar da pasta de dados dele, e uma cópia de `/copias/registo` ao lado. As duas têm de ser da conta com que o Postgres corre.
2. Na cópia do registo, tira o `.partial` ao fim do nome do último ficheiro.
3. No `postgresql.auto.conf` da pasta de dados, apaga a linha de `synchronous_standby_names`, se existir, e acrescenta `restore_command = 'cp "/<cópia do registo>/%f" "%p"'`.
4. Arranca o Postgres e, como administrador, pergunta-lhe até que hora chegou:

   ```sql
   select pg_last_xact_replay_timestamp() at time zone 'Europe/Lisbon';
   ```

   **Tem de ser depois da última fatura que alguém recebeu**, seja de que empresa for. Tudo se repõe pela ordem em que foi gravado, por isso não falta nada anterior a essa hora. Confirma-o com o último PDF ou email que encontrares, na base de dados dessa empresa:

   ```sql
   select document_number, saved_at at time zone 'Europe/Lisbon' from documents order by saved_at desc limit 5;
   ```

   **Se a fatura não aparecer, não passes daqui**: os números das que faltam seriam usados outra vez. Pára o Postgres, revê os passos 1 a 3 e arranca-o outra vez. Os registos dele dizem até onde leu: a última linha `restored log file "<nome>" from archive` tem de ter o nome do último ficheiro do registo.

   Uma hora vazia só está certa se nada se gravou depois da cópia inteira. Nesse caso, a fatura aparece e essa linha também.
5. Só então, deixa-o gravar: `select pg_promote();`
6. Em cada empresa, segue [Repor uma cópia](#repor-uma-cópia) a partir do `use-restored-copy`. O programa não consegue provar que as faturas estão lá todas, e por isso encerra as séries como em qualquer reposição. Antes de confirmar, compara o último número que ele mostra com a última fatura enviada.
7. Volta a ligar a outra máquina, do `select` do passo 1 até ao passo 4, com uma pasta de registo vazia. Até lá, estás sem segunda cópia.

**Continua a fazer as cópias com o `pg_dump`.** Esta segue o servidor em tudo, incluindo o que lá se estragar por engano.

**O disco da outra máquina também enche, e então ninguém emite.** Depois de cada cópia inteira, apaga as que já não queres e o registo anterior à mais antiga que guardas. O nome a dar ao [`pg_archivecleanup`](https://www.postgresql.org/docs/18/pgarchivecleanup.html) está na linha `START WAL LOCATION` do `backup_label` dessa cópia, entre parênteses:

```sh
pg_archivecleanup /copias/registo <nome>
```

Um teste emite, pára a outra máquina, apaga o servidor e recupera tudo, a cada mudança do programa (`servidor/tests/second_copy.rs`). As duas máquinas são lá duas pastas: ensaia-o uma vez com as tuas.

### Experimentar uma versão

Uma versão com um defeito na verificação podia dar por alterados documentos que estão certos, e parar todas as empresas ao mesmo tempo. **Antes de cada `migrate`, experimenta a versão nova em cópias.** O `serve` antigo continua a trabalhar. Se só tens empresas inventadas, que podes voltar a criar, podes saltar isto.

**Antes de começar:**

- **O espaço.** É preciso lugar para outra cópia inteira de cada empresa, no disco do Postgres onde as repuseres. O `\l+` do `psql` diz quanto ocupa cada base. Se o disco encher, a instalação a sério também pára. Com uma [segunda máquina](#guardar-tudo-noutra-máquina), as cópias vão também para o disco dela. Na dúvida, usa outro servidor.
- **O tempo.** Conferir demora cerca de 8 segundos por cada 100 mil documentos, depois do tempo de repor.
- **Os dados.** As cópias têm nomes, moradas e NIF de clientes. Guarda-as como a base verdadeira, e apaga-as no fim.

1. Faz uma cópia de cada empresa e repõe-na noutra base, com outro começo de nome e o mesmo resto. Como administrador do Postgres, em `bash`, este ciclo trata de todas, no mesmo servidor. Se a tua instalação não começa por `open_fatura`, muda-o nos dois sítios:

   ```text
   (
     set -eo pipefail
     psql -d postgres -Atc "select datname from pg_database where datname ~ '^open_fatura(_[0-9a-f]{32})?$'" |
     while read -r base; do
       copia="ensaio${base#open_fatura}"
       createdb --owner=open_fatura_owner "$copia"
       pg_dump -Fc "$base" | pg_restore --single-transaction --dbname="$copia"
     done
   )
   ```

2. Com o programa da versão **nova**, a pasta das chaves de sempre e sem `OPEN_FATURA_COMPANIES`, que é da instalação a sério. Liga-te diretamente ao Postgres, e não através do PgBouncer:

   ```text
   OPEN_FATURA_DATABASE=postgres://localhost/ensaio open-fatura try-update
   ```

3. Faz o que ele disser, conforme acabar:

   | Acaba com | Quer dizer | O que fazes |
   |---|---|---|
   | `0` | A versão lê todos os documentos das cópias, e abria as empresas | Vê se estão lá todas as empresas do `list-companies` **do programa que tens instalado**, com os documentos que esperas, e segue |
   | `5` | **Não a instales** | A versão que tens continua a servir. Avisa quem produz o programa |
   | `1` | Ainda não a instales: falta uma cópia, uma chave ou uma palavra-passe, um nome está errado, ou esta compilação não abria a empresa | Corrige e corre-o outra vez |

   **Para avisar,** usa a [comunicação privada do GitHub](https://github.com/gustavoalmaguiar/open-fatura/security/advisories/new), e nunca um issue, que é público. Se não tens conta no GitHub, basta não a instalares e esperares pela versão seguinte. Envia só a parte que começa por `PARA ENVIAR`: não tem NIF, nomes nem números de documentos. Lê-a antes. A parte `SÓ PARA SI` tem-nos.

4. Apaga as cópias, uma de cada vez. O comando diz os nomes, o servidor e a porta, mas nunca as apaga nem escreve como: **noutro servidor, o mesmo nome pode ser o da base verdadeira.** Põe sempre o servidor e a porta que ele disse, e pergunta primeiro se ainda é uma cópia:

   ```text
   psql -h <servidor> -p <porta> -U open_fatura_owner -d <cópia> -Atc "select t.xmin <> t.written_by or t.itself <> 'public.this_database'::regclass or t.database <> d.oid from this_database t, pg_database d where d.datname = current_database()"
   dropdb -h <servidor> -p <porta> -U open_fatura_owner -i <cópia>
   ```

   **Só a apagues se a primeira linha responder `t`** e o nome for um dos que criaste no passo 1. É a mesma pergunta que o comando faz. Se responder `f` ou não responder nada, pode ser a verdadeira: não a apagues. O `-i` mostra o nome e pede que confirmes.

   Se disser que `this_database` não existe, o `pg_restore` não chegou ao fim, ou a cópia é de uma versão muito antiga. Vê com `\dt`: sem nenhuma tabela, podes apagá-la. Com tabelas, só se tiveres a certeza de que foi o passo 1 que a criou. Antes de repetires o passo 1, apaga as que ele já criou.
5. **Só se acabou com `0`,** [atualiza a sério](#atualizar). A cópia de segurança que conta é a que se faz lá, já com o programa parado.

**Uma empresa que já estava parada prova menos.** Em cada série, a conferência fica na primeira diferença, e não diz o que há depois dela. Vem numa lista à parte.

**Só trabalha em cópias, porque lhes atualiza as tabelas.** Antes de mexer em alguma, confere todas as que têm aquele começo de nome, e volta a conferir cada uma na ligação com que a atualiza. Se uma puder ser a verdadeira, ou se houver alguém ligado a ela, não muda nenhuma. Enquanto atualiza uma, ninguém a consegue pôr a uso. Só dá por cópia a que foi feita com o `pg_restore` ou a partir de outra base. Uma recuperada com os ficheiros do servidor inteiro não conta, porque pode ser a única que resta. Também recusa as de versões de antes de uma base saber dizer se é uma cópia: essas não se conseguem experimentar, e atualizam-se só com a cópia de segurança do passo 3 de [Atualizar](#atualizar).

**O que isto não prova:** esta versão só leu e conferiu os documentos. Não emitiu, não imprimiu nem exportou, e as cópias não têm o que se emitiu depois delas.

### Repor uma cópia

Quem volta a uma cópia de segurança perde o que se fez depois dela, e as séries voltavam a dar os mesmos números a documentos diferentes. O [Despacho n.º 8632/2014](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Despacho_n%C2%BA_8632_2014_03_07.pdf) manda fechar as séries em uso, abrir outras (2.5.1) e registar quantas vezes isto aconteceu (3.1.3). Um comando trata disso, e **até lá a base de dados não aceita documentos, anulações nem recibos, e ninguém entra**. [Como o descobre](base-de-dados.md#uma-cópia-reposta) está no desenho.

**Fazer a cópia.** Como administrador do Postgres, uma base de cada vez. O nome de cada uma está em `open-fatura list-companies`:

```text
pg_dump -Fc --file=copia.dump <base de dados>
```

Guarda-a num sítio onde só entre quem gere o Postgres. **Repõe só cópias de um sítio de confiança.**

**Repô-la:**

1. Pára o `open-fatura serve`. **Se vais repor noutra máquina, desliga primeiro o da antiga, e não o voltes a ligar.** As duas passavam documentos com os mesmos números, e nenhuma dava por isso. Se a base estragada ainda existir, guarda-a com outro nome, que não comece por `open_fatura`:

   ```text
   psql -d postgres -c 'alter database <base de dados> rename to estragada'
   ```

2. Repõe a cópia noutra base, sempre inteira. O nome só tem minúsculas sem acentos, algarismos e `_`:

   ```text
   createdb --owner=open_fatura_owner reposta
   pg_restore --single-transaction --dbname=reposta copia.dump
   ```

   Noutro servidor, corre primeiro o `setup.sql` e instala [a extensão da pesquisa](#procurar-com-erros-de-escrita), se o antigo a tinha. Sem isso, o `pg_restore` recusa a cópia inteira.

3. Põe-na a uso, com `OPEN_FATURA_DATABASE`, `OPEN_FATURA_KEYS` e `OPEN_FATURA_COMPANIES` definidas, e diz-lhe o nome `reposta`:

   ```text
   open-fatura use-restored-copy
   ```

O comando mostra a empresa e o último número de cada série, e só depois de escreveres o NIF muda alguma coisa. A seguir atualiza as tabelas, vê se a cópia tem todas as proteções desta versão e confere todos os documentos. Se alguma coisa falhar, não fecha nenhuma série, e a base continua sem poder emitir. Recusa também se a empresa estava parada, ou se já estiver noutra base desta instalação. Se houver outra no mesmo Postgres, com qualquer nome, pergunta se está mesmo posta de lado.

| Depois do comando | Porquê |
|---|---|
| Todas as séries estão fechadas | O Despacho não distingue. Incluir as de recibos, as de formação e as que pareciam por usar é leitura nossa: a cópia não sabe quais se usaram |
| Nenhuma palavra-passe serve. Um administrador recebe um código, e dá os dos outros | A cópia traz as antigas, e traz de volta quem saiu |
| Os emails dos clientes estão por confirmar, e não se envia nada para eles | Alguém pode ter mudado de ideias depois da cópia. Confirma-se em cada ficha, quando for preciso |
| Cada documento diz que pode já ter seguido por email | O que se enviou depois da cópia perdeu-se. Nada se envia outra vez sozinho |
| **Os endereços que se apagaram depois da cópia voltam** | A cópia não sabe que se apagaram. Quando apagares um, aponta fora do programa o dia e o código do cliente, sem o endereço, e apaga-o outra vez se repuseres uma cópia de antes desse dia |
| Cada rascunho pede confirmação antes de sair | Pode ter sido emitido depois da cópia |
| Os documentos imprimem-se como segunda via | O original pode já estar com o cliente |

**No fim, o comando escreve duas listas:** o que entregar ao administrador com o código, e o que fazer depois de ele confirmar. **Não cries as séries novas antes disso, e diz ao administrador que também não as crie.** Ele tem um botão para isso no ecrã, que lhe lembra primeiro a lista que lhe entregaste. Sem elas ninguém emite, e o que foi anulado ou recebido depois da cópia ainda não está certo.

- **Se parar a meio**, corre-o outra vez com o mesmo nome. Se as séries já estiverem fechadas, acaba o que falta e não conta outra vez.
- **Uma imagem do disco**, ou uma cópia de uma versão antiga a que já se correu o `migrate`, não se nota. O comando pergunta então se é mesmo uma cópia, e com um sim faz o mesmo.
- **A base de antes não volta a abrir** depois de uma cópia tomar o lugar dela, se o ficheiro de `OPEN_FATURA_COMPANIES` o disser. É lá que fica a conta, além da base, porque uma cópia mais antiga não a sabe. Aparece no `list-companies`. Se o ficheiro não se conseguir ler ao arrancar, o `serve` não o pode saber, e abre-a: vê os registos antes de deixar alguém trabalhar.
- **Para ensaiar uma reposição**, usa outro servidor de Postgres e outro ficheiro em `OPEN_FATURA_COMPANIES`. Se um ensaio escreveu no ficheiro da empresa a sério, ela deixa de abrir. **Não corras o comando nela:** tira a linha com `restored=` que o ensaio juntou, e ela volta a abrir em cerca de um minuto.
- **Mudar de servidor com o `pg_dump` conta como repor.** O `pg_upgrade` não. Em Debian e Ubuntu, o `pg_upgradecluster` [usa o `pg_dump` se não lhe disseres outra coisa](https://manpages.debian.org/trixie/postgresql-common/pg_upgradecluster.1.en.html): usa `-m upgrade`. Depois, arranca o `serve` antes de fazer outra cópia.
- **Se recuperares o servidor inteiro**, corre o comando para cada empresa.
- **Sem ninguém a responder**, o ficheiro de `--from` tem `database`, `nif`, `administrator` (o nome de entrada de quem recebe o código), `done_by` e `was_stopped`, que diz se a empresa estava parada. Se nada mostrar que é uma cópia, também `is_a_copy`. Se a empresa estiver noutra base do mesmo servidor, `put_aside`, com os nomes das que já não se usam. Para as séries de uma empresa reposta, o do `create-series` tem `never_used`.

### Ligar ao Postgres por um socket

O Postgres também aceita ligações por um socket, com `postgres://%2Fvar%2Frun%2Fpostgresql/open_fatura`. Mas em Debian e Ubuntu, de origem, ele não olha aí para a palavra-passe: só deixa entrar quem tiver no sistema o mesmo nome da conta (`peer`), e recusa sempre as nossas. Por isso, `localhost` é o caminho mais simples.

Se quiseres mesmo o socket, junta estas linhas ao [`pg_hba.conf`](https://www.postgresql.org/docs/18/auth-pg-hba-conf.html), antes das que começam por `local`, e corre `select pg_reload_conf()` como administrador. No ficheiro de palavras-passe, escreve `*` no lugar da máquina.

```text
local   postgres,"/^open_fatura"   open_fatura_owner,open_fatura_app,open_fatura_checks   scram-sha-256
```

### Arrancar e parar

**Ao arrancar**, o `serve` espera pelo Postgres enquanto ele não responder, e escreve-o nos registos logo ao início e depois a cada minuto. O `migrate` desiste ao fim de 10 segundos. Recusa-se a arrancar, e diz o que fazer, se nenhuma empresa se puder usar: porque falta uma conta, as tabelas são de outra versão, a base de dados não está em UTF-8, uma conta contorna as proteções ou as chaves não são as que assinaram os documentos. Se for só uma empresa, as outras trabalham, e os registos dizem o que falta a essa.

**Uma chave trocada não pára nenhuma empresa**, e um documento alterado numa empresa não impede as outras de trabalhar. [As duas coisas distinguem-se](base-de-dados.md#uma-chave-trocada-ou-um-documento-alterado) pela própria assinatura. A base de dados sabe que chave é cada versão desde o primeiro documento que ela assinou, e com outra essa empresa não abre.

Só uma instalação com documentos de antes disso pode ficar em dúvida. Como cada base só tem uma empresa, ela não abre enquanto a dúvida durar. Confirma então que a chave dessa versão, em `OPEN_FATURA_KEYS`, é a certa. **Se for, alguém alterou o documento: trata a empresa como parada**, como se diz [mais à frente](#sem-ninguém-pedir), e não emitas mais nada nela. Se nenhum outro documento provar a chave, a dúvida não acaba, nem com uma chave nova: guarda esta base como está e começa outra. Só há dados inventados, por isso não se perde nada.

### Atualizar

As bases de dados mudam com o programa, e só num sentido: uma versão antiga não sabe trabalhar com as tabelas de uma mais nova. **Por isso a ordem conta, e o passo 4 não tem volta.** O programa fica parado do passo 2 ao 5. Quase todo esse tempo é o das cópias.

1. **Compila a versão nova noutra pasta**, como no [passo 1 da instalação](#experimentar), sem mexer na que está a trabalhar. Se a que tens foi compilada com o produtor fictício, para [emitir faturas de formação](#emitir-uma-fatura-de-formação), compila esta da mesma maneira. O programa fica então em `target/debug/open-fatura`.

   **Antes de parares a antiga,** [experimenta a nova em cópias](#experimentar-uma-versão). Só segues se acabar com `0`. A única exceção são cópias que ele diga serem de uma versão muito antiga, porque não se conseguem experimentar. Uma cópia sem tabelas não ficou reposta: apaga-a e repete o passo 1 de lá.
2. **Pára a antiga**, com Ctrl-C ou SIGTERM, e espera que escreva `stopped`. Se alguma coisa a arranca sozinha, como o systemd, desliga também isso, em todas as máquinas onde ela esteja. **O programa que assina fica a correr:** o novo fala com ele pelo mesmo socket. Se o parares, o de testes faz outra chave.
3. **Faz uma [cópia de cada base de dados](#repor-uma-cópia)**, já com o programa parado, para não faltar nenhum documento. Guarda com elas a pasta de `OPEN_FATURA_KEYS` e o ficheiro de `OPEN_FATURA_COMPANIES`.
4. **Atualiza as tabelas**, com o programa novo e as mesmas variáveis:

   ```text
   open-fatura migrate
   ```

   Está feito quando disser `Bases de dados atualizadas:` e o número das tuas empresas. Se pedir o `servidor/setup.sql`, corre o da versão nova e repete. Se uma empresa falhar, as outras ficam atualizadas, e o comando diz qual foi e porquê: resolve isso e corre-o outra vez, que ele não repete o que já fez. Se disser também `Já tinham as tabelas desta versão:`, essas não mudaram: vê se correste mesmo o programa novo, ou se já o tinhas corrido. Se alguém estiver a prender uma tabela, o comando di-lo ao fim de 10 segundos, com a maneira de ver quem é, e continua sozinho quando ela ficar livre.
5. **Arranca a nova**, com `OPEN_FATURA_PRINTING` e, se a usares, `OPEN_FATURA_SCREENS` a apontar para o que veio com ela:

   ```text
   open-fatura serve
   ```

6. **Confere antes de deixar alguém trabalhar.** Os registos têm de dizer `ready at` e, logo a seguir, `checked the documents of` com o número das tuas empresas. O `open-fatura list-companies` não pode mostrar nenhuma `PARADA` que não o estivesse antes.

Quem estava a meio de um rascunho continua nele, e as sessões também continuam.

**Não voltes a arrancar a versão antiga, nem por um instante.** Se a nova já tiver emitido um documento, as versões de antes [desta proteção](#o-que-isto-não-resolve) leem-no como se alguém o tivesse alterado, e **param a empresa**; as outras só não a abrem. Voltar à nova não solta uma empresa que já parou, e o [`reopen-company`](#reabrir-uma-empresa-parada) ainda não aceita relatos. Quando o passo 6 estiver certo, apaga só o programa dela, `target/servidor/open-fatura`, na pasta antiga. **Não apagues a pasta toda:** se seguiste este guia, o programa que assina está a correr a partir dela.

**Se já a arrancaste por engano,** pára-a, arranca a nova e corre `open-fatura list-companies`. Se aparecer uma empresa `PARADA`, segue o que se diz em [Sem ninguém pedir](#sem-ninguém-pedir), em "Se uma empresa parar". Se não aparecer nenhuma, não aconteceu nada.

**Se a nova não servir**, deixa-a parada e fala com quem produz o programa. Voltar atrás é [repor as cópias](#repor-uma-cópia) do passo 3, com a versão antiga: perde-se o que se fez depois delas, todas as séries fecham e as palavras-passe deixam de servir.

### Recuperar as chaves públicas

Se perderes a pasta em `OPEN_FATURA_KEYS`, por exemplo ao mudar de máquina, as empresas que já assinaram documentos não abrem, e o programa diz que versões faltam. Há três maneiras de as repor, da melhor para a pior:

1. **De uma cópia da pasta.**
2. **A partir da chave privada**, se a tiveres. A pública refaz-se sempre igual. A de testes nunca fica guardada, por isso não dá para isto:

   ```sh
   openssl pkey -in <chave privada> -pubout -out ~/open-fatura-dados/chaves/1.txt
   ```

3. **Da base de dados**, que guarda uma cópia de cada chave que já assinou documentos:

   ```sh
   target/servidor/open-fatura recover-keys
   ```

   Usa `OPEN_FATURA_DATABASE`, `OPEN_FATURA_KEYS` e a conta `open_fatura_checks`. Não substitui nenhum ficheiro. As que faltam ficam com o nome `1.por-confirmar`, e o programa não arranca enquanto alguém não as confirmar e lhes mudar o nome para `1.txt`. Quem altere documentos na base de dados também pode trocar lá a chave, por isso compara cada uma com a privada ou com uma cópia que não tenha estado nesse servidor. O comando diz como. **Se não tiveres nem uma nem outra, não a confirmes:** fala com quem produz o programa. Se só tiveres dados inventados, começa outra base de dados.

**Se o programa disser que `1.txt` não é a chave que a base de dados conhece** e não tiveres mexido nas chaves, não a troques. Refaz a pública a partir da privada, noutro ficheiro, e compara. Se for igual a `1.txt`, foi a base de dados que alguém alterou: guarda uma cópia dela como está e trata as empresas como paradas, como se diz [mais à frente](#sem-ninguém-pedir).

### Mudar de chave

Depois da certificação, só o produtor pode mudar de chave, e tem de o comunicar primeiro à AT ([Despacho n.º 8632/2014](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Despacho_n%C2%BA_8632_2014_03_07.pdf), 2.1.4). As versões são números seguidos (2.1.3), e **o número de uma chave nunca se volta a usar**, nem que ela se tenha perdido. Esta última regra é [nossa](base-de-dados.md#uma-chave-trocada-ou-um-documento-alterado). Se alguém se enganar, o programa não emite com ela, e as empresas que têm a antiga não abrem, e nenhuma empresa pára.

Quem muda de chave junta primeiro a pública nova às que já lá estão, com o número a seguir, e reinicia o `open-fatura serve`, que continua a assinar com a antiga. Só depois arranca o programa de assinatura com a chave nova e o mesmo socket.

Para o experimentar, pára o assinante de testes e arranca-o outra vez. Ele faz a chave e dá-lhe o número. Até reiniciares o `open-fatura serve`, emitir responde `signing_unavailable`.

O documento seguinte já sai com a chave nova, na mesma série. A chave pública antiga fica na pasta para sempre, porque é com ela que se conferem os documentos que assinou.

**Em `http://localhost`, usa o Chrome, o Edge ou o Firefox.** O Safari [não guarda aí um cookie `Secure`](https://bugs.webkit.org/show_bug.cgi?id=232088), e ninguém consegue entrar. Com HTTPS não há este problema.

**Para parar**, `SIGTERM` ou Ctrl-C. Deixa de aceitar pedidos, espera que acabe tudo o que já tinha começado e só depois sai. Uma verificação a meio é interrompida, e o arranque seguinte faz outra. No fim, escreve `stopped` nos registos. Quase sempre são segundos. Um ficheiro SAF-T de uma empresa grande pode levar até 55. Só se o Postgres desaparecer a meio é que pode esperar 5 minutos. Quem o gere pode ter um limite seu, e deve dar-lhe pelo menos um minuto. O Docker, por omissão, só dá [10 segundos](https://docs.docker.com/reference/cli/docker/container/stop/).

**`stopped` só fala do `open-fatura`.** Antes de desligar a máquina ou de copiar os ficheiros da base de dados, pára também o programa de assinatura e o Postgres, por esta ordem. Uma cópia dos ficheiros com o Postgres a correr [não serve](https://www.postgresql.org/docs/18/backup-file.html). O [`pg_dump`](https://www.postgresql.org/docs/18/backup-dump.html) não precisa de nada parado.

**Se `stopped` não aparecer, o que conta é o processo ter acabado.** Parado antes de escrever `ready at`, sai sem o dizer. Se o mataram, basta arrancá-lo outra vez. De uma emissão a meio, a base de dados grava tudo ou nada: quem a pediu emite o mesmo rascunho outra vez, e recebe o documento que já existe ou um novo, nunca os dois.

`GET /health` diz só que o programa está vivo. Não pergunta nada à base de dados, ou quem o vigia reiniciava-o sem razão.

### Sem ninguém pedir

Ao arrancar e uma vez por dia, confere os documentos de todas as empresas, apaga as sessões e tentativas antigas e os [ficheiros SAF-T](#o-ficheiro-saf-t) que ficaram de um programa que morreu. Se um documento foi alterado, a empresa pára e o motivo fica na base de dados, em `integrity_failures`. O mesmo acontece quase sempre se alguém abrir esse documento antes: [a exceção](base-de-dados.md#uma-chave-trocada-ou-um-documento-alterado) é uma chave que nunca foi registada. Os registos só ajudam a dar por isso mais cedo: `company ... is stopped`, com o comando que [descreve a paragem](#descrever-uma-empresa-parada). Se a verificação não chegar ao fim, repete passados 15 minutos. O prazo de um dia conta-se desde a última vez, e não depende das horas do relógio.

No fim, confere outra vez o que também conferiu ao abrir a empresa: que a base de dados tem a empresa dos seus documentos, e que as chaves em `OPEN_FATURA_KEYS` são as que ela conhece. Se não, só essa empresa deixa de abrir, com `company_unavailable`, e as outras continuam. Os registos dizem porquê, em `A base de dados ... não se pode usar`. O programa volta a tentar a cada minuto.

**Uma verificação que não acaba não prova nada.** Se os registos continuarem a dizer `wasn't checked` ou `weren't checked`, vê se o Postgres está a correr e aceita ligações, o que ele escreveu nos registos dele, e se há espaço em disco. Até uma chegar ao fim, não se sabe se os documentos estão intactos.

Conferir demora cerca de 13 segundos por cada 100 mil documentos, numa máquina ocupada, e gasta cerca de 10 MB de memória com faturas normais: só tem um documento em memória de cada vez ([medições](base-de-dados.md#conferir-a-cadeia)).

A verificação não tem um prazo, porque uma empresa grande pode demorar muito e tem de ser conferida até ao fim. Em vez disso, uma segunda ligação pergunta ao Postgres, a cada minuto, se a primeira ainda está a trabalhar. Se ele não responder ou já não a conhecer três vezes seguidas, a verificação desiste e volta a tentar.

**Se uma empresa parar**, não emite nem anula, mas os outros documentos continuam a ver-se. Não apagues nada, guarda uma cópia da base de dados como está e avisa quem produz o programa, com o que o [`describe-stopped-company`](#descrever-uma-empresa-parada) escreve. A lei só deixa voltar a usá-lo depois de o **produtor** fazer um relato técnico a identificar o que aconteceu ([Decreto-Lei n.º 28/2019](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto_Lei_28_2019.pdf), artigo 11.º, n.º 2, alínea c)): quem instala não o pode fazer por ele. O relato envia-se à AT, pelo e-Balcão ([dúvida 4.5](duvidas-at.md)). O que é preciso repor está em [Encontrar alterações](base-de-dados.md#encontrar-alterações). O comando para [a voltar a abrir](#reabrir-uma-empresa-parada) já existe, mas ainda não aceita nenhum relato. Enquanto só houver documentos de formação, continua noutra base de dados e guarda esta como está.

**Depois da certificação, uma empresa parada continua a ter de passar faturas.** Pode passá-las no Portal das Finanças ([Decreto-Lei n.º 28/2019](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto_Lei_28_2019.pdf), artigo 4.º-A, n.º 1) ou em impressos de uma tipografia autorizada, que depois se recuperam para o programa (artigo 4.º, n.º 4; [Despacho n.º 8632/2014](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Despacho_n%C2%BA_8632_2014_03_07.pdf), 2.4). Lemos que os dois servem durante a paragem ([dúvida 4.10](duvidas-at.md)). O programa di-lo a quem tenta emitir, mas nessa altura é tarde para os preparar. Por isso, garante antes que cada empresa:

- consegue abrir "Faturas e Recibos > Emitir" no Portal das Finanças, sem emitir nada. A AT abriu-o às empresas por fases, e não encontrámos nenhum aviso de que já chegou a todas;
- tem um livro de faturas de uma tipografia autorizada, de reserva;
- sabe a quem ligar.

### Quem produz o programa

Antes da certificação, todos os documentos são de formação e levam no cabeçalho os dados de quem produz o programa ([Despacho n.º 8632/2014](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Despacho_n%C2%BA_8632_2014_03_07.pdf), 1.5). O produtor mete-os na versão que aloja, e essa não se publica. Não ficam na configuração, porque quem instala não os pode trocar, nem no código, porque uma versão modificada saía com a nossa identidade. Ainda não existem ([dúvida 6.3](duvidas-at.md)). Até lá, emitir e exportar o SAF-T respondem `no_producer`, validar um rascunho também o diz, e os registos avisam ao arrancar.

**Para experimentar a emissão**, há uma compilação com um produtor fictício. [Usa-se assim](#emitir-uma-fatura-de-formação).

- **Os documentos não servem para nada**, e o programa di-lo ao arrancar.
- **Nunca se publica.** Com otimizações, como em `--profile servidor` ou `--release`, nem compila, e o CI confirma-o.
- **Usa uma base de dados só para isto.** Um documento não se apaga, por isso uma compilação destas não abre uma empresa com documentos de uma versão verdadeira. Uma versão normal também recusa os documentos fictícios, mesmo que ainda não emita: de outra forma, só se descobria quando houvesse uma que emitisse, já com outros dados lá dentro.

**Essa compilação também pode fingir que envia emails**, para se ver cada resposta nos ecrãs. Só o faz com `OPEN_FATURA_EXAMPLE_EMAILS=yes`, e di-lo ao arrancar. Nenhuma mensagem sai do computador. Nas outras compilações a variável não existe, e o programa não arranca com ela.

A resposta depende do que está antes da arroba, em endereços acabados em `.example`, que [nunca são de ninguém](https://www.rfc-editor.org/rfc/rfc2606.html). **Em formação, os emails seguem para a própria empresa**, por isso é o endereço dela que conta.

| Endereço | Resposta |
|---|---|
| `aceita@loja.example` | `accepted` |
| `lento@loja.example` | `accepted`, ao fim de 5 segundos |
| `perde-se@loja.example` | `unknown` |
| `recusa@loja.example` | `refused`, com `address` |
| `mais-tarde@loja.example` | `refused`, com `later` |
| `mensagem@loja.example` | `refused`, com `message` |
| `instalacao@loja.example` | `refused`, com `installation` |
| Qualquer outro | `refused`, com `installation`. `detail` diz porquê |

**Se mudar quem produz o programa, abrem-se séries novas**, e os documentos antigos ficam nas deles. É como lemos a resposta da AT ([dúvida 6.14](duvidas-at.md)). **O programa ainda não o faz:** com a mesma base de dados, arranca, continua as séries antigas e só avisa nos registos. E o SAF-T só leva um produtor no cabeçalho, que é o da versão que o exporta.

### Emitir uma fatura de formação

Depois dos passos de [Experimentar](#experimentar), com a empresa, a sessão e a série já criadas. **O que sai daqui não é uma fatura, nem serve para formação:** é só para ver o programa a funcionar, com dados inventados. **A partir daqui, esta base de dados só serve para experiências.**

1. No terminal do `open-fatura serve`, pára-o com Ctrl-C e arranca a compilação com o produtor fictício, com as mesmas variáveis:

   ```sh
   cargo build --locked -p open-fatura-servidor-http --features example-producer
   target/debug/open-fatura serve
   ```

2. No outro terminal, isto evita repetir o mesmo em cada pedido. O primeiro mostra o identificador da empresa, em `company_id`, e o da entrada, em `entry`:

   ```sh
   pede() { curl -sS -w '\n' -b ~/open-fatura-dados/sessao -H "Open-Fatura-Entry: $ENTRADA" -H 'Origin: http://localhost:8080' -H 'Content-Type: application/json' "$@"; }
   pede http://localhost:8080/app/sessions
   ```

   Com eles, o segundo mostra o identificador da série, em `id`. Todos os pedidos seguintes levam a entrada, [para o servidor conferir que é a do cookie](contrato.md#regras). Se voltares a entrar, repete este passo, porque a entrada muda:

   ```sh
   ENTRADA=<identificador da entrada>
   EMPRESA=http://localhost:8080/app/companies/<identificador da empresa>
   pede $EMPRESA/series
   ```

3. Cria um cliente, um artigo e um rascunho. Quem pede é que escolhe os identificadores, e `If-None-Match: *` diz que é para criar e não para mudar. O preço é sem IVA:

   ```sh
   SERIE=<identificador da série>
   CLIENTE=01980000-0000-7000-b000-000000000001
   ARTIGO=01980000-0000-7000-c000-000000000001
   FATURA=01980000-0000-7000-a000-000000000001
   pede -X PUT -H 'If-None-Match: *' $EMPRESA/customers/$CLIENTE --data '{"code": null, "nif": "599999993", "name": "Cliente de Exemplo", "address": "Rua Inventada, 1", "city": "Lisboa", "postal_code": "1000-001", "country": "PT", "is_taxable_person": true}'
   pede -X PUT -H 'If-None-Match: *' $EMPRESA/products/$ARTIGO --data '{"code": null, "kind": "S", "description": "Hora de trabalho", "unit": "h", "usual": null}'
   pede -X PUT -H 'If-None-Match: *' $EMPRESA/drafts/$FATURA --data '{"series_id": "'$SERIE'", "date": null, "customer": {"record": "'$CLIENTE'"}, "lines": [{"product_id": "'$ARTIGO'", "description": null, "quantity": "2", "unit_price": "10.00", "discount_percent": "0", "tax_region": "PT", "vat_category": "NOR", "vat_percent": "23", "exemption_code": null, "tax_point_date": null}], "payments": [], "withholdings": [], "waives_withholding": false}'
   ```

4. Procura o artigo com um erro de escrita. Se não aparecer nada, falta a extensão `fuzzystrmatch` ao Postgres ([o que instalar](#procurar-com-erros-de-escrita)):

   ```sh
   pede "$EMPRESA/products?q=trablho" | grep '"approximate":true'
   ```

5. Confere o rascunho. A resposta traz os totais, o que falta corrigir em `problems` e o `fingerprint`, que diz que versão do rascunho foi vista:

   ```sh
   pede -X POST $EMPRESA/drafts/$FATURA/check
   ```

6. Emite-o com esse `fingerprint` e guarda o PDF. Se a resposta se perder, repete o pedido: dá a mesma fatura, e nunca outra.

   ```sh
   pede $EMPRESA/drafts/$FATURA/issue --data '{"fingerprint": "<fingerprint>", "confirmed": []}'
   pede -X POST $EMPRESA/documents/$FATURA/pdf | sed 's/.*"pdf":"\([^"]*\)".*/\1/' | base64 -d > ~/open-fatura-dados/fatura.pdf
   ```

Está certo se `~/open-fatura-dados/fatura.pdf` abrir com "Impressor de testes: este documento não tem valor" e "Documento emitido para fins de Formação", com os dados do produtor fictício no cabeçalho em vez dos da empresa. Só tem texto: o desenho das faturas verdadeiras é de [outro programa](assinar-e-imprimir.md).

### Procurar com erros de escrita

"Oficna" encontra "Oficina" com a extensão [`fuzzystrmatch`](https://www.postgresql.org/docs/18/fuzzystrmatch.html), que faz parte do Postgres. O `open-fatura create-company` e o `open-fatura migrate` criam-na sozinhos, porque a dona da base de dados o pode fazer sem ser administradora. Em Debian e Ubuntu, vem no próprio pacote `postgresql-18`, e no Homebrew também. Noutros sistemas pode estar num pacote à parte, que costuma chamar-se `postgresql-contrib`.

**Sem ela, tudo o resto funciona.** A pesquisa só não encontra o que tenha erros, e o `migrate` e o `serve` escrevem-no nos registos, uma só vez, com o nome da primeira base de dados onde falta. Não é preciso reiniciar o programa depois de o resolver:

- **Não está instalada:** instala o pacote e corre outra vez `open-fatura migrate`.
- **O Postgres recusa-a**, porque quem o gere não deixa criar extensões: um administrador corre, em cada base de dados, `create extension fuzzystrmatch schema public`.
- **Está noutro esquema:** o programa só a procura no `public`. Um administrador muda-a com `alter extension fuzzystrmatch set schema public`.

## O servidor web à frente

**Para desenvolver, não precisas dele.** Faz falta a quem alojar o programa para empresas, e isso só está previsto para quem o produz, depois da certificação ([dúvidas 1.1 e 2.2](duvidas-at.md)). O mesmo vale para o que aqui se diz sobre cópias de segurança e atualizações.

É ele que trata do HTTPS, sem o qual o browser não guarda a sessão. O programa não acredita em nada do que ele acrescenta, como `X-Forwarded-For`, nem usa o `Host`.

O programa tem os seus próprios limites para ligações, pedidos, memória e tempo, e não depende dele para continuar de pé. Tem lugares para cada pessoa que entrou, e outros para os pedidos sem sessão. O que só ele pode fazer é limitar os pedidos **por endereço**. Experimentámos estas duas configurações, sem a parte do HTTPS, com o nginx 1.30.9 e o Caddy 2.11.9.

### nginx

```nginx
limit_req_zone $binary_remote_addr zone=open_fatura:10m rate=20r/s;
log_format sem_pesquisa '$remote_addr [$time_local] "$request_method $uri" $status';

server {
    listen 443 ssl;
    server_name faturas.exemplo.pt;
    ssl_certificate     /etc/ssl/faturas/fullchain.pem;
    ssl_certificate_key /etc/ssl/faturas/privkey.pem;

    client_max_body_size 16m;
    send_timeout 180s;
    access_log /var/log/nginx/open-fatura.log sem_pesquisa;

    location / {
        limit_req zone=open_fatura burst=100 nodelay;
        proxy_pass http://127.0.0.1:8080;
        # Sair de 40 empresas de uma vez apaga 40 cookies, que não cabem nos 4 KB habituais.
        proxy_buffer_size 16k;
    }
}
```

- **Tamanho:** por omissão, o nginx recusa [mais de 1 MB](https://nginx.org/en/docs/http/ngx_http_core_module.html#client_max_body_size), e um rascunho com 2000 linhas pode passar disso. Com 16 MB, quem recusa é o programa, que diz porquê.
- **Tempos:** com o nginx à frente, são os dele que contam para quem está na internet. Recebe o pedido inteiro [antes de o passar](https://nginx.org/en/docs/http/ngx_http_proxy_module.html#proxy_request_buffering), sem prazo total, desde que o envio não pare [60 segundos](https://nginx.org/en/docs/http/ngx_http_core_module.html#client_body_timeout). O [`send_timeout`](https://nginx.org/en/docs/http/ngx_http_core_module.html#send_timeout) é o de quem lê devagar: de origem são 60 segundos, e aqui os 3 minutos do programa. Não baixes `proxy_read_timeout` dos 60 segundos: depois de receber o pedido, o programa responde em 55, e assim a pessoa recebe o `support_id`.
- **Pedidos por endereço:** [`limit_req`](https://nginx.org/en/docs/http/ngx_http_limit_req_module.html). Um escritório inteiro costuma sair pelo mesmo endereço, por isso não apertes muito. O `burst=100` conta os pedidos que chegam de repente, como os ficheiros dos ecrãs, e não quantos se respondem ao mesmo tempo. Disso tratam [os lugares do programa](#o-que-confere-em-cada-pedido).

### Caddy

```caddyfile
{
	log default {
		format filter {
			request>uri regexp \?.* ""
			request>headers>Open-Fatura-Entry delete
		}
	}
	servers {
		timeouts {
			read_header 10s
			read_body 2m
			read_body_idle 30s
			write_idle 3m
		}
	}
}

faturas.exemplo.pt {
	request_body {
		max_size 16MB
	}
	reverse_proxy 127.0.0.1:8080 {
		lb_try_duration 60s
	}
	log {
		format filter {
			request>uri regexp \?.* ""
			request>headers>Open-Fatura-Entry delete
		}
	}
}
```

- **Tamanho:** a documentação do Caddy [não indica um limite](https://caddyserver.com/docs/caddyfile/directives/request_body) por omissão.
- **Tempos:** com o Caddy à frente, também contam [os dele](https://caddyserver.com/docs/caddyfile/options#timeouts). Os 2 minutos de `read_body` são os que o programa dá a um rascunho. Com 30 segundos em `read_body_idle`, quem recusa um envio parado é o programa, que diz porquê. O `write_idle` é o de quem lê devagar: de origem é 1 minuto, e aqui os 3 do programa.
- **Pedidos por endereço:** o Caddy de origem não o faz. Há um [módulo à parte](https://github.com/mholt/caddy-ratelimit), que não é oficial.

### As pesquisas nos registos dele

Uma pesquisa leva no endereço o nome ou o NIF que a pessoa escreveu. Passar à página seguinte não junta mais nada: leva só o identificador da última ficha. O nginx [grava os endereços completos](https://nginx.org/en/docs/http/ngx_http_log_module.html) por omissão, e o Caddy também, [se lhe pedirem registos](https://caddyserver.com/docs/caddyfile/directives/log). As configurações acima tiram a parte da pesquisa.

O Caddy também grava os cabeçalhos dos pedidos. [Já esconde o cookie](https://caddyserver.com/docs/caddyfile/directives/log), e a configuração acima tira a [entrada](contrato.md#regras), que não é segredo, mas junta os pedidos da mesma sessão.

No Caddy, são precisos os filtros nos dois sítios. Os do endereço tratam dos registos de acesso, e o [`log default`](https://caddyserver.com/docs/caddyfile/options#log) trata dos erros, que também levam o endereço: por exemplo, quando o programa está parado.

**No nginx, isso não chega ao `error_log`**, que escreve o pedido completo quando o programa não responde, com o texto da pesquisa, e não tem um formato que se escolha. Não se consegue tirar. Trata esse ficheiro como dados de clientes: pouca gente a lê-lo, e apagado cedo.

### Obrigar ao HTTPS

`Strict-Transport-Security` diz ao browser para só abrir este nome por HTTPS. O programa não o envia, porque [vale para todas as portas do nome](https://www.rfc-editor.org/rfc/rfc6797.html), incluindo as de outros programas. Se tudo o que lá está tiver HTTPS, liga-o à frente:

```text
nginx:  add_header Strict-Transport-Security "max-age=63072000" always;
Caddy:  header Strict-Transport-Security "max-age=63072000"
```

O browser lembra-se durante esse tempo, em segundos. Para desfazer, envia `max-age=0` por HTTPS. Cada browser só esquece quando voltar a abrir a página, por isso começa com poucos minutos.

## O que confere em cada pedido

Vem da tabela do contrato, por isso um pedido novo não entra sem isto:

| O quê | Resposta |
|---|---|
| O endereço existe, com identificadores válidos | `not_found` |
| `Sec-Fetch-Site` e `Origin` dizem que vem dos ecrãs. Para mudar dados, pelo menos um tem de vir | `other_site` |
| Tudo o que não seja `GET` vem em `application/json` | `invalid_request` |
| Nos pedidos que precisam de sessão, conta só o cookie da empresa do endereço. [`Open-Fatura-Entry`](contrato.md#regras) vem uma só vez e é a entrada do cookie. Sem ele, a página é de uma versão antiga | `other_entry` ou `invalid_request` |
| Há uma sessão que ainda vale, nos pedidos que podem responder `signed_out`. Pergunta-se à base de dados antes de receber o corpo | `signed_out` |
| A pessoa não tem de mudar primeiro a palavra-passe | `must_change_password` |
| A pessoa tem menos de 8 pedidos ao mesmo tempo. O seguinte espera 2 segundos | `try_again` |
| Há menos de 16 pedidos sem sessão a ser respondidos, de todos os endereços juntos. [Com quem falar](#com-quem-falar) não conta | `try_again` |
| Há menos de 16 sessões a ser conferidas ou fechadas. A seguinte espera 2 segundos | `try_again` |
| A empresa tem menos de 16 pedidos a ser respondidos, 4 pessoas a entrar e 4 sessões a ser conferidas. O seguinte espera 2 segundos | `try_again` |
| `If-Match: "3"` ou `If-None-Match: *`, e nunca os dois | `precondition_required` ou `invalid_request` |
| O corpo não passa de 2 MB num rascunho, que chega para 2000 linhas, e de 64 KB no resto | `too_large` |
| O corpo é o do contrato, e não há corpo nem parâmetros onde ninguém os lê | `invalid_request` |
| Nas pesquisas, `limit` vai de 1 a 200, nada se repete e não há U+0000 | `invalid_request` |
| O corpo chega em 30 segundos. O de um rascunho tem 2 minutos, e não pode parar mais de 15 segundos | `try_again` |
| Para enviar por email: a empresa tem menos de 2 envios a seguir, e o programa menos de 4. O servidor de email é de outros, e preso demora 40 segundos. Com [outra máquina](#guardar-tudo-noutra-máquina), cada envio ocupa também um dos 3 lugares de quem grava na empresa, por isso sobra sempre um para emitir | `try_again` |
| Há menos de 128 rascunhos a chegar e memória para este, e menos de 64 pedidos a ser respondidos | `try_again` |

- **Um pedido que começou acaba sempre**, mesmo que a ligação caia ou que a pessoa desista. Ao fim de 55 segundos sem resultado, a resposta é `internal_error`, mas o trabalho continua. A exceção é um [ficheiro SAF-T](#o-ficheiro-saf-t), que só serve a quem o espera. Esse prazo é um só para conferir a sessão, esperar por um lugar e responder, e não conta a chegada do corpo. O que não acabar em 5 minutos já não acaba, porque o Postgres desapareceu: desiste-se, como quando a ligação cai. Se for [a outra máquina](#guardar-tudo-noutra-máquina) que parou, desiste-se ao fim de 10 a 20 segundos.
- **Um corpo recusado lê-se até ao fim**, até 16 MB, sem o guardar. Sem isso, o browser ainda estava a enviar quando a ligação fechava, e a pessoa nunca sabia o motivo.
- **Os 8 lugares são da pessoa em cada empresa, e não da sessão**, porque qualquer um pode entrar muitas vezes. Contam desde que a sessão é conferida até a resposta sair toda. Como um rascunho tem no máximo 2 MB, os de uma pessoa nunca ocupam mais de 16 MB. Um PDF pode ter até 64 MB, e quem o lê devagar fica com o lugar ocupado até ao fim.
- **Quem já entrou tem sempre lugares.** Dos 64, os pedidos sem sessão só usam 16, e conferir as sessões outros 16. Usar um convite conta como pedido sem sessão, mesmo para quem já entrou. Ver em que empresas se entrou e sair de todas contam com as sessões a conferir.
- **Uma recusa só fala do pedido que a recebeu.** Nenhuma diz que o anterior não emitiu.
- **O que se emite lê-se para responder antes de ficar gravado**, na mesma transação. Se não se conseguir ler, nada se emitiu. Por isso, quem for retirado da empresa nesse instante recebe o documento que emitiu, ou nada saiu. Se a rede falhar, continua a não se saber. Quem saiu já não tira o PDF: pede-o a outra pessoa. Custa à série mais 2 a 3 ms por fatura, e cerca de 50 ms numa com 1900 linhas. Esta leitura não prende nada, por isso não muda a ordem por que as emissões esperam umas pelas outras.
- **Quando um rascunho não pode ser emitido**, a emissão pára no primeiro problema. O programa valida-o a seguir, para `invalid_draft` os trazer todos.
- **Sem ligação à base de dados**, a resposta é `try_again`, porque nada se fez. Se a ligação cair a meio, é `internal_error`, porque ninguém sabe.
- **Cada ligação tem memória para um corpo de 64 KB**, que nunca espera pelos outros. O que um rascunho tiver a mais sai de 64 MB que todos partilham.
- **A velocidade mínima para gravar um rascunho** depende do tamanho. Um normal, com 2000 linhas, tem cerca de 500 KB e passa a 5 KB por segundo. Com 200 letras em cada linha, precisa de 11, e os 2 MB inteiros precisam de 18. O ecrã desiste mais cedo, ao fim de [minuto e meio](contrato.md#quando-a-resposta-se-perde), por isso pede um pouco mais: 6 KB por segundo no rascunho normal.
- **Um ficheiro SAF-T tem dois prazos.** Os 55 segundos são para o fazer. Um segundo antes do fim, o programa desiste dele: já ninguém o recebia, e continuava a ocupar o lugar de outro. Depois tem um minuto para sair, mais o tempo que o tamanho levar a 50 KB por segundo. São cerca de 4 minutos para 9 MB, e uma hora para 177.
- **E tem lugares próprios**, que só ocupa quem trabalha na empresa. O seguinte espera 2 segundos e recebe `try_again`:

  | O quê | Ao mesmo tempo | Porquê |
  |---|---|---|
  | A ser feitos | 2, e 1 por empresa | Cada um lê todos os documentos da empresa |
  | No disco, desde o início até ao último byte | 8, 2 por empresa e 1 por pessoa | O disco pode ser o do Postgres |

  Oito ligações lentas de pelo menos quatro empresas deixam as outras à espera. É no máximo o prazo de cima, que é curto para ficheiros pequenos, mais 3 minutos se quem lê parar mesmo no fim.
- **Uma ligação fecha-se se a resposta não avançar durante 3 minutos.** Quem lê a menos de cerca de 3 KB por segundo pode ser cortado: o sistema de quem lê só diz que tem espaço de tempos a tempos. Medimo-lo em macOS. Com um servidor web à frente, conta [o prazo dele](#o-servidor-web-à-frente).
- **Os limites estão em `Limits`**, em `serve.rs`, com a razão de cada um.
- **`405` não existe:** um método errado é `not_found`, porque o contrato não tem outro código.
- **Fora disto fica o que nem chega a ser HTTP:** o hyper responde `400` ou `431` sem corpo, ou fecha a ligação.

### Sessão

Entrar e mudar a palavra-passe dão um cookie novo, e sair apaga-o. Se o browser já tinha uma sessão nessa empresa, entrar acaba com ela, ou ficava aberta sem ninguém a poder fechar. Há um cookie por empresa, `__Host-session-` e o identificador dela, e cada um só conta para a sua. Leva `Secure`, `HttpOnly`, `SameSite=Lax` e `Path=/`. Com [este prefixo](https://developer.mozilla.org/docs/Web/HTTP/Reference/Headers/Set-Cookie), o browser recusa um que venha de outro nome do mesmo domínio. Com `Strict`, quem abrisse uma ligação recebida por email parecia não ter entrado. A proteção contra outros sites é a de cima, que segue a [OWASP](https://cheatsheetseries.owasp.org/cheatsheets/Cross-Site_Request_Forgery_Prevention_Cheat_Sheet.html): compara com o endereço configurado e recusa quando os dois cabeçalhos faltam.

**Um browser entra em 40 empresas, no máximo.** Os cookies vão todos no mesmo cabeçalho, até 5 KB, e o nginx recusa mais de [8 KB numa linha](https://nginx.org/en/docs/http/ngx_http_core_module.html#large_client_header_buffers). Na seguinte, o browser esquece a mais antiga, e a sessão dela acaba por falta de uso.

**Ninguém descobre por aqui que empresas usam o programa.** Entrar pelo NIF responde sempre `wrong_credentials`: se não houver essa empresa, se o nome ou a palavra-passe não estiverem certos, ou se for preciso esperar depois de muitas tentativas. O trabalho é o mesmo e uma recusa demora sempre 2 segundos. Também responde assim se a base de dados dessa empresa estiver avariada, por isso o ecrã diz que pode ser isso. `try_again` só vem quando o Postgres não responde a ninguém, e `invalid_fields` quando o que se escreveu não tem a forma de um NIF.

### Registos

Vão para a saída de erros, uma linha por pedido, sem a hora, que quem os guarda acrescenta:

```text
292aa19f-fa77-4cf2-8748-33c394cbf9e0 POST /app/companies/{company}/receipts/{id}/pdf 500 InternalError 1 ms: the printing program isn't available
```

O primeiro valor é o `support_id` de um erro interno e de `month_takes_too_long`, que a pessoa vê no ecrã e te pode dizer. O endereço é o da tabela, com `{company}` e `{id}` em vez dos valores. **Nada do que veio num pedido vai para os registos.** As funções de `log.rs` só aceitam textos do próprio programa ou da configuração, por isso uma mensagem do Postgres, que pode trazer a linha recusada com os dados de um cliente, não passa. De um `panic` fica só o ficheiro e a linha.

Se ninguém conseguir usar o programa e os registos tiverem `OtherSite`, o endereço em `OPEN_FATURA_ORIGIN` pode não ser o que as pessoas abrem. A linha acaba com o que o programa esperava: `expected https://faturas.exemplo.pt`.

**Um pedido que demora mais de 55 segundos pode ter duas linhas**, com o mesmo primeiro valor. A primeira diz que já ninguém espera (`nobody waits any longer`), e a segunda diz como acabou. Numa emissão, só a segunda diz se o documento saiu. **Se ela faltar, ou vier com `InternalError`, isso não prova que o documento não saiu:** repete-se o mesmo pedido, que nunca emite um segundo documento, ou procura-se o documento. A segunda também sai quando não há resultado nenhum: `it panicked after nobody waited`, ou `it never ended, and was given up` ao fim de 5 minutos. Só não sai se o próprio programa parar antes. Quando se desiste de um ficheiro SAF-T, há uma só: escreve-a quem desistir primeiro, o programa que o faz ou quem espera por ele.

Os pedidos nunca esperam pelos registos. Se quem os guarda deixar de ler, ficam em fila até 10 000 linhas. As seguintes perdem-se, e uma linha diz quantas foram.

### O ficheiro SAF-T

Leva os dados de todos os clientes de uma empresa, e por isso não fica em lado nenhum:

1. **Enquanto se faz**, está numa pasta só dele, `open-fatura-saft-<identificador>`, que só a conta do programa consegue abrir. Fica na pasta temporária do sistema, ou na que `TMPDIR` disser.
2. **Assim que está pronto, perde o nome**, e a pasta desaparece. O sistema apaga-o quando a resposta acaba, ou quando o programa acaba, seja como for.
3. **Se a exportação falhar**, a pasta apaga-se logo. Se quem pediu se for embora, a exportação acaba, e a pasta apaga-se a seguir. Ao fim dos 55 segundos, pára a meio e apaga-se na mesma.
4. **Se o programa morrer a meio**, a pasta fica. O arranque seguinte apaga-a, ainda antes de procurar o Postgres, que pode não arrancar com o disco cheio. Depois repete-o uma vez por dia. As de um programa que ainda está a correr, como a versão anterior numa atualização, estão bloqueadas, e não se tocam. Se mudares `TMPDIR`, apaga tu as que ficaram na pasta antiga.

**Com o disco cheio não há ficheiro**: apaga-se o que estava escrito, quem pediu recebe `internal_error`, e os registos dizem `the disk with the temporary files (TMPDIR) is full`. Repetir não adianta até alguém arranjar espaço. Experimentámo-lo com um disco de 3 MB. O Postgres também pára de gravar se o disco dele encher, e ninguém emite. **Por isso, se a pasta temporária estiver no mesmo disco, conta com espaço para ela.** Um ano com 100 mil documentos são 177 MB, e podem estar lá oito ficheiros ao mesmo tempo. Em algumas distribuições, como o [Debian 13](https://www.debian.org/releases/trixie/release-notes/issues.en.html), `/tmp` está em memória: aí, aponta `TMPDIR` para uma pasta em disco, que só a conta do programa consiga abrir.

A resposta leva [`X-Accel-Buffering: no`](https://nginx.org/en/docs/http/ngx_http_proxy_module.html#proxy_buffering), para o nginx não guardar uma cópia no disco dele.

## Os ecrãs

Estão em [`web/`](../web/src/app.tsx). Por agora servem para entrar, escolher a empresa, escrever uma fatura, emiti-la, descarregar o PDF, corrigi-la ou anulá-la, registar o que o cliente pagou, e fazer o ficheiro SAF-T. Quem administra vê as pessoas da empresa, convida-as, muda o que podem fazer, ajuda-as a entrar e tira-as. **Este comando compila o que falta, cria três empresas inventadas e diz o endereço e a palavra-passe:**

```sh
scripts/try-screens.py
```

Com `--empty`, há uma só empresa, sem séries, clientes nem faturas: a primeira série cria-se no ecrã. O comando dá o código do administrador e o endereço onde se usa, como numa instalação nova. Ctrl-C pára tudo e apaga os dados, que estão numa pasta nova em `/tmp`. Com `--keep`, ficam lá.

| O que os ecrãs fazem | Porquê |
|---|---|
| Dizem todos que é só para desenvolver, com dados inventados, também enquanto abrem e quando falham. O aviso está na raiz da página, e os percursos procuram-no em cada imagem que ela desenha | Ninguém pode usar o programa antes da certificação, nem para experimentar |
| Não guardam nada no browser. O que se escreve grava-se no servidor, e o que ainda não se gravou só existe nessa página | Num computador partilhado, a pessoa seguinte via os clientes da anterior |
| O que falta gravar continua a gravar-se noutra empresa ou na lista delas, até a pessoa sair. Só se diz alguma coisa se não se conseguir, ou se a página for fechar | O botão "Voltar" do browser não avisa ninguém antes de mudar de página |
| O endereço diz a empresa, o rascunho e se está em revisão. Quando não se sabe se uma fatura saiu, também o diz | Recarregar ou voltar atrás não perde nada, e ninguém começa outra fatura da mesma venda |
| Se a sessão acabar a meio, a pessoa entra outra vez por cima, e o que escreveu está lá. Só se for a mesma | Entrar outra pessoa nunca continua o trabalho da primeira |
| Conferem quem está a usar antes de cada tentativa de emitir. Não haver resposta não conta como "é a mesma pessoa" | O nome de quem emite fica no documento para sempre |
| Dizem em cada pedido de que entrada são. Se alguém entrar na mesma empresa noutro separador, também a mesma pessoa, param, escondem o que lá está e mostram os nomes, que voltam a ler antes de cada escolha | Os separadores partilham a sessão, e só quem está à frente do ecrã sabe quem é |
| Quem continua com outro nome começa sempre do início | O endereço podia ser o de uma venda por emitir de quem lá estava antes |
| Os separadores avisam-se uns aos outros de que a sessão mudou, sem dizer de quem é nem guardar nada | Com duas janelas lado a lado, os dados de uma pessoa ficavam à vista da seguinte |
| Tratam cada empresa à parte. O que acontece à sessão de uma não mexe nas outras, e a lista diz com que nome se está em cada uma | O mesmo nome em duas empresas são duas contas, e no mesmo browser podem estar duas pessoas |
| Quando a pesquisa só encontra nomes parecidos, dizem-no, e o Enter não escolhe nenhum sem alguém o marcar com as setas. Cada cliente mostra o NIF e a localidade | Faturava-se a quem tem um nome parecido, e uma fatura não se desfaz |
| O Enter só escolhe o que está marcado na lista, e nada está marcado antes de ela chegar | Escolhia-se o que ninguém tinha visto |
| Uma resposta que chegue tarde não troca o que a pessoa já escolheu, nem a leva para outro ecrã. Passa tudo por [`turn.ts`](../web/src/parts/turn.ts), e [um teste](../web/src/turn-rule.test.ts) falha se alguma ficar de fora | Numa rede lenta, faturava-se a outro cliente |
| Quem desiste de criar uma ficha a meio do pedido fica a saber que ela pode existir. Criá-la outra vez não faz duas | O pedido que já partiu não se chama de volta |
| Quem sai da revisão sem resposta pára as tentativas, saia por onde sair. Ao voltar, vê se o documento saiu antes de poder escrever, e não o pede outra vez enquanto o primeiro pedido vai a caminho | A fatura emitia-se depois, já com outra coisa escrita no rascunho |
| Se um documento sair enquanto alguém escreve nele, mostram o que tinha escrito, para copiar | O que se escreveu depois não está no documento, e já não há onde o gravar |
| Antes de entregarem um PDF, confirmam com o servidor que a sessão ainda é a de quem o pediu. Se a rede falhar nesse momento, ou não disser nada em 10 segundos, guardam-no à espera, dizem-no e voltam a perguntar. Se a sessão acabou ou já é outra, deitam-no fora. Trocar de empresa também conta | Os separadores partilham a sessão, e um original só há um |
| O que uma página tem de quem o pediu, como a ligação para guardar outra vez o mesmo PDF, desaparece quando a sessão acaba, quando entra outra pessoa e quando se sai da página. Quem o faz é [`mine.ts`](../web/src/session/mine.ts), e [um teste](../web/src/turn-rule.test.ts) falha se um ficheiro ou um código for pedido de outra maneira | Um browser pode voltar a mostrar uma página tal como estava |
| Ao sair de uma empresa, dizem onde ainda há sessão aberta neste browser, e deixam sair de todas | Quem se levanta depois de sair pode pensar que saiu das outras |
| Ao sair de todas, dizem se alguma não respondeu | A sessão dela continua no browser, e quem se levanta de um computador partilhado tem de o saber |
| A quem foi retirado da empresa, dizem isso, e deixam copiar o que não se gravou | Pedir-lhe que entre outra vez era mandá-lo tentar o que nunca funciona |
| Para corrigir, perguntam o que aconteceu, e nunca se é para anular, creditar ou debitar | Quem se engana na fatura não sabe os nomes. A tabela está no [contrato](contrato.md#anular-ou-corrigir) |
| Antes de emitir uma nota ou de anular, dizem o que acontece à fatura, ao cliente e ao IVA, e até quando | Não se desfaz, e o prazo e a prova são de quem emite |
| Relêem a fatura antes de gravar uma nota. Se alguém a corrigiu entretanto, param e mostram as notas que já contam, com o valor e quem as emitiu. Não refazem a conta sozinhos | Duas pessoas davam o mesmo desconto, ou creditavam duas vezes a mesma devolução, e o servidor não sabe que é a mesma |
| Ao anular, perguntam se o original ficou com o cliente, se já saiu, e nunca respondem pela pessoa. Se não houver registo de ter saído, deixam-na dizer que o cliente o recebeu, porque uma cópia de segurança reposta pode não o saber. Se ele for descarregado entretanto, nada se anula e perguntam | Um documento anulado não pode ficar com o cliente, e só ela sabe onde está |
| Se só o cliente está errado e ele ficou com o original, pedem-no primeiro de volta, e só depois propõem outra fatura no lugar desta. Perguntam se quem a recebeu é o cliente certo, sem responder por ninguém | Um nome ou um NIF errado também é "o cliente errado", e aí os dois documentos são para a mesma pessoa |
| Antes de emitirem uma fatura no lugar de outra, perguntam por cada nota anterior se foi verdadeira ou se só servia para corrigir a fatura. Se sair outra nota entretanto, voltam a perguntar | O programa não o sabe, e cobrava o que já tinha voltado |
| Depois de sair uma fatura no lugar de outra, a página dela diz a quem falta enviar cada documento, com o texto para copiar. Diz que a nota credita a fatura errada, e nunca que a anula | Quem recebeu a fatura errada não sabe porque lhe chega uma nota, e não tem de saber de quem era a compra |
| A quem não pode anular, dizem-no no fim, com o endereço para enviar a um administrador. Nunca propõem uma nota no lugar disso | Uma nota de crédito para desfazer um engano deixa a contabilidade errada |
| Para um recibo, perguntam quanto entrou, quando e como, e propõem o que falta. Os totais vêm do servidor | Quem recebe olha para a conta do banco, e não para uma fatura |
| Se entrar um recibo ou uma nota enquanto alguém escreve o seu, nada se emite sem a pessoa marcar que viu, também se recomeçar noutra página. O que tinha escrito antes já não conta | Duas pessoas registavam o mesmo dinheiro, e o servidor não sabe se é outro |
| O que o servidor passa a dizer nunca se aceita em silêncio: mostra-se o que mudou, com os recibos de cada documento, também ao juntar outra fatura. A que já não tem nada por receber sai, e diz-se qual foi | O dinheiro de outra pessoa ainda cabia no que faltava, e saía um segundo recibo |
| O que sai é o que a página mostra quando se carrega no botão. Se o que se acabou de escrever ainda a vai mudar, carregar mostra-o primeiro, e só se emite ao carregar outra vez | Um recibo diferente do que se via não se corrige, só se anula |
| Se entrou menos do que falta, perguntam se o resto foi imposto retido, sem responder por ninguém, e nada sai sem a resposta. Ela só vale para as faturas e os valores de que se falava: com outros, perguntam outra vez. Se entrou tudo não perguntam, e só quem pode ter dispensa a pode dizer. Com várias faturas, perguntam de qual foi | Quem não conhece a retenção fica com uma dívida que não existe, e com o recibo errado |
| Tirar uma das maneiras de pagar nunca aumenta outra: o que faltar fica por receber | Um recibo não pode dizer que entrou por transferência o que não entrou |
| Enquanto não se souber se um recibo saiu, a mesma fatura abre sempre esse | Cada registo tem o seu identificador, e um segundo podia dar dois recibos do mesmo dinheiro |
| Quando o cliente retém imposto, mostram as leis todas, com as mais prováveis primeiro, e não fazem a conta | Quem retém é o cliente, e o programa não sabe quanto ele reteve |
| No imposto do selo, escolhe-se a verba por palavras. Para outra, pedem só o código, e explicam-no se o servidor o recusar | O SAF-T só leva o código da verba, e quem passa o recibo pensa em seguros, e não em 22.2 |
| Para o SAF-T, propõem o mês passado, e deixam escolher outro mês ou um ano inteiro. Dizem antes se o período ainda não acabou. Quem só passa faturas não vê este ecrã | Comunica-se o mês que acabou, e um ficheiro a meio do mês parecia completo. Leva os dados de todos os clientes, e quem passa faturas não precisa dele |
| O ficheiro SAF-T entrega-se só a quem o pediu, com a mesma confirmação de um PDF, e o ecrã larga-o. Se a pessoa mudar de período ou de ecrã antes de ele chegar, já não se descarrega | Tem o nome e o NIF de todos os clientes, e chegava o de um mês que já não era o escolhido |
| O mês que propõem conta-se pela hora do servidor, que vem em cada resposta (`Date`). Se o mês mudar com a página aberta, mostram o novo, e nada se pede antes de a pessoa o ver | Aberta em dezembro, a página ainda propunha novembro em janeiro |
| Enquanto o servidor acaba outro ficheiro da empresa, dizem-no e voltam a pedir sozinhos, até um minuto | O servidor só faz um de cada vez, e quem muda de período não tem de saber porquê |
| Se um documento foi alterado depois de emitido, o ecrã do SAF-T diz que não vale a pena repetir, e quem se avisa. Não mostra o botão | Parecia uma falha de rede, e alguém ficava a tentar |
| Para convidar, perguntam se é o contabilista, e a quem vai passar faturas se também pode anular e gerir pessoas. Nada vem escolhido, e dizem antes de enviar o que cada um passa a poder | Com acesso a mais, um contabilista podia emitir em nome da empresa, e isso não se desfaz |
| O código de um convite só aparece na página que o acabou de pedir, uma vez, e só a quem o pediu. Desaparece quando a sessão acaba ou é de outra pessoa, e ao sair da página. Não vai no endereço, nem numa mensagem de erro, nem fica no browser. Se alguém fechar a página antes de o copiar, o browser pergunta | Quem tiver o código entra no lugar da pessoa |
| Antes de dar outro código a um convite, vêem se ele ainda existe. Se a pessoa já entrou, ou se alguém o retirou ou mudou, dizem-no, e não o fazem outra vez | Pedir um código refaz um convite que outro administrador tirou |
| Se já houver alguém com o mesmo nome, avisam, e nunca impedem | Podem ser duas pessoas, ou a mesma convidada duas vezes |
| Quando o servidor recusa uma coisa por falta de permissão, voltam a ler a sessão | O acesso pode ter mudado, e a página continuava a mostrar o que já não era para aquela pessoa |
| A quem é a única pessoa que administra a empresa, dizem que só quem aloja o programa lhe pode repor a palavra-passe | Mais ninguém lhe pode dar um código, e só o descobria quando já não conseguia entrar |
| À única pessoa que administra a empresa, não mostram como deixar de o fazer nem como sair. Dizem-lhe que dê primeiro esse acesso a outra | O servidor recusava, e ela só o sabia depois de tentar |
| A quem não consegue entrar, perguntam o que aconteceu, e nunca que pedido fazer. Se outra pessoa puder saber a palavra-passe, não dão um código: dizem os três passos | Um código não tira de lá quem já a sabe |
| Dizem quando cada pessoa entrou para a empresa e quem a convidou. Se não souberem quem foi, não dizem nada | Pode ter sido quem gere a instalação |
| Depois de tirarem alguém, mostram quem está na empresa, com quem administra em primeiro lugar e depois quem entrou há menos tempo, e deixam tirar também quem não se conhece | Quem sabia a palavra-passe pode ter convidado outra pessoa, e essa já entrou |
| O que o servidor já fez diz-se sempre, mesmo que a lista nova não chegue | Quem não visse que tirou uma pessoa pensava que ela ainda lá estava |
| Se alguém mudou uma pessoa entretanto, mostram-na como está agora, e nada se grava nem se tira sem carregar outra vez | Um ecrã antigo devolvia um acesso que já se tinha tirado |
| Se algo mudar depois da revisão, dizem o quê, e só emitem depois de a pessoa marcar que viu a versão nova | Um segundo toque no mesmo botão não é uma revisão |
| Só mostram contas feitas pelo servidor. Enquanto não chegam, dizem "A calcular…" | Um total antigo ao lado de um preço novo é um engano à espera de acontecer |
| Mostram os valores ao cêntimo, como o PDF, e o preço de cada unidade com as casas que alguém escreveu | O servidor faz a conta com até dez casas, e um total assim não se lê. Um preço de 0,335 € mostrado como 0,34 € era outro preço |
| Ao corrigir um preço, dizem o da fatura, o desconto e quanto fica com ele, com quatro casas e "cerca de" se tiver mais de seis. O preço certo escreve-se já com o desconto. Quem escrever o que lê diz que está certo, e não sai nota do que se arredondou | Um preço com desconto pode ter dez casas, que ninguém lê. E quem escrevesse o preço sem o desconto fazia uma nota com o valor errado |
| Se o que se vê não somar, explicam-no ao lado do valor que não bate certo, com as palavras do PDF | Nada está errado, mas quem faz a conta à mão pensa que está |
| Numa nota que acerta cêntimos, dizem isso, e quanto. Se ainda faltar explicar algum, dizem também que o que se vê está arredondado | O total dela não é o dos valores exatos: leva o cêntimo que faltava às outras |
| Comparam com a última fatura do mesmo cliente, e avisam do que for muito diferente | É onde se vê um preço com um zero a mais. Nunca impede de emitir |
| Só mudam sozinhos o mês numa descrição quando não pode ser outra coisa | "Rua 5 de Outubro" não é o mês do trabalho. A regra está em [`months.ts`](../web/src/draft/months.ts) |

Quem sabe de sessões e de empresas é só `web/src/session/`, e todos os textos estão em `web/src/texts/`.

O servidor lê os ficheiros da pasta ao arrancar e ficam em memória. Nenhum endereço consegue abrir outro ficheiro, e atualizar a pasta não mistura duas versões: é preciso reiniciar. Um endereço que não é de um ficheiro recebe `index.html`, e um ficheiro que não existe recebe `not_found`. O que está em `/assets/` fica no browser para sempre, e tem de ter um resumo do conteúdo no nome, como faz o Vite.

A política de segurança (`Content-Security-Policy`) só deixa correr ficheiros do próprio endereço, sem scripts nem estilos escritos na página. Quem puser o motor em WebAssembly nos ecrãs tem de juntar `'wasm-unsafe-eval'`.

## Dependências

| Crate | Licença | Porquê |
|---|---|---|
| `axum` 0.8.9 | MIT | Os endereços |
| `hyper` 1.13.1 e `hyper-util` 0.1.22 | MIT | Já vêm com o axum. O `axum::serve` não limita as ligações nem o tempo dos cabeçalhos |
| `form_urlencoded` 1.2.3 | MIT ou Apache-2.0 | Lê as pesquisas. Já vinha com o `sqlx` |
| `base64ct` 1.8.3 | MIT ou Apache-2.0 | Escreve o PDF na resposta. Já era do programa de assinatura |

Contando as indiretas, entram 18 crates novas, todas permissivas e sem falhas conhecidas no [OSV](https://osv.dev) a 27 de dezembro de 2026. Não precisámos do `tower-http`: a verificação da origem dele deixa passar quando os dois cabeçalhos faltam.

O programa compila-se com um perfil próprio, `servidor`. No `release`, um `panic` acaba com o processo inteiro, e um só pedido deitava abaixo os dos outros.

## Os casos

| Momento | Caso | O que acontece |
|---|---|---|
| Chega | Formulário ou script de outro site | Recusado, `other_site` |
| Chega | JSON partido, campo a mais, número em vez de texto | `invalid_request`, sem repetir o que veio |
| Chega | Corpo sem fim, ou sem dizer o tamanho | `too_large`, sem o guardar |
| Chega | Cabeçalhos ou corpo a conta-gotas | A ligação fecha, ou `try_again` |
| Chega | Mais rascunhos grandes ao mesmo tempo do que a memória para eles | `try_again`, e a memória volta quando cada um acaba. Os corpos pequenos passam sempre |
| Chega | Quem pede e não lê a resposta | A ligação fecha. Até lá, ocupa um dos lugares dessa pessoa |
| Chega | Um rascunho por uma rede lenta | Tem 2 minutos, se não parar. Um que já foi recusado tem 30 segundos |
| Chega | Rascunhos lentos em muitas ligações | Só 128 ao mesmo tempo, das 512 ligações. O seguinte recebe `try_again` |
| Chega | Um rascunho com 2000 linhas | Grava-se, valida-se e emite-se. Com 2001 é `invalid_fields`, com `too_many_lines` |
| Chega | Metade de um pedido, e a ligação cai | Nada se faz |
| Chega | `../`, ficheiros escondidos e ligações simbólicas na pasta dos ecrãs | Nunca se servem |
| Chega | Uma sessão inventada, com a forma certa | `signed_out`, antes de receber o corpo |
| Chega | Um nome de entrada que não existe | A mesma resposta, o mesmo tempo de cálculo e a mesma contagem de um que existe |
| Chega | Dois campos errados ao usar um convite | Os dois na mesma resposta |
| Chega | Um convite com um código de utilizador errado e sem nome | Os dois na mesma resposta |
| Chega | Um nome de empresa vazio, ou com letras que o PDF não sabe escrever | `invalid_fields`, também para quem cria a empresa |
| Encontra | O código de utilizador de quem já saiu | `user_code_taken` |
| Encontra | Um convite para outra pessoa com o mesmo código, ainda dentro do prazo | `already_invited`, e o primeiro continua a servir |
| Encontra | Dois administradores com a mesma lista aberta. Um tira o papel a uma pessoa, e o outro corrige-lhe o nome | O segundo recebe `changed_meanwhile`, e o papel não volta |
| Encontra | Dois administradores saem, ou deixam de o ser, ao mesmo tempo | Só um consegue. O outro recebe `last_administrator` |
| Encontra | Uma pessoa que também trabalha noutra empresa | São duas contas. Recuperar o acesso ou mudar a palavra-passe numa não muda a outra |
| Encontra | Quem já trabalhou na empresa usa um convite, com o nome e a palavra-passe que tinha | Volta como quem era, com o mesmo código de utilizador |
| Encontra | Uma base de dados que não se consegue usar | Só a empresa dela recebe `company_unavailable`, que manda avisar quem gere o programa. Até o programa dar por isso, em menos de um minuto, `try_again`. Se for uma coisa que passa sozinha, como a base ter ligações a mais ou o Postgres estar a arrancar, é sempre `try_again` |
| Encontra | Uma empresa que não existe | `wrong_credentials` ao entrar, `invalid_code` com um código e `signed_out` no resto. Se houver uma base que nunca se conseguiu ler, pode ser essa, e a resposta é a dela: `company_unavailable`, ou `try_again` se passar sozinho |
| Encontra | Quem não é administrador pede a lista das pessoas | `not_allowed`. De outra empresa, `signed_out`, porque a sessão só serve na sua |
| Encontra | O Postgres ainda não arrancou | Espera por ele, e só depois aceita pedidos |
| Encontra | Tabelas de outra versão, conta em falta ou com privilégios a mais, chave trocada | A empresa não abre, e os registos dizem o que fazer. Se forem todas, não arranca |
| Encontra | Falta uma chave que já assinou documentos | As empresas que a usaram não abrem, e os registos dizem qual é e como a [recuperar](#recuperar-as-chaves-públicas) |
| Encontra | Uma chave tirada da base de dados que ninguém confirmou | Não arranca, e diz como a confirmar |
| Encontra | Uma versão que ainda nenhum documento provou, numa instalação antiga | Arranca, e os registos dizem qual é. Não se emite com ela até a verificação encontrar um documento que a prove |
| Encontra | Uma chave nova com o número de uma antiga | As empresas que têm a antiga não abrem, nem as que ainda não assinaram nada com esse número. Se o programa já estivesse a correr, não emitem nem gastam o número, e nenhuma empresa fica marcada como parada |
| Encontra | O Postgres cai a meio e volta | `try_again` enquanto está em baixo. As sessões continuam |
| Encontra | A máquina do Postgres desaparece, e as ligações ficam abertas | O pedido responde ao fim de 55 segundos e devolve o lugar ao fim de 5 minutos. A verificação desiste ao fim de 3 |
| Encontra | Sair com a base de dados em baixo | `try_again`, e o cookie fica, porque a sessão não acabou |
| Encontra | Dois separadores, com empresas diferentes | A empresa vai no endereço |
| Encontra | Dois separadores, e um sai ou muda de pessoa | É o mesmo cookie: o outro recebe `other_entry`, ou `signed_out` se ninguém voltou a entrar. O pedido não faz nada |
| Encontra | Sair, e a resposta chega depois de alguém voltar a entrar | O browser apaga o cookie novo, e é preciso entrar outra vez. O servidor não o pode evitar, porque um cookie apaga-se pelo nome, e não pelo valor |
| Repete | Usar um código, e a resposta perde-se | Repetir dá `invalid_code`. Entrar com o que se escolheu funciona |
| Repete | Mudar a palavra-passe, e a resposta perde-se | A sessão antiga acabou. Entra-se com a nova |
| Repete | Pedir um código para alguém, e a resposta perde-se | Pedir outra vez dá um código novo, e só esse serve |
| Repete | Mudar ou retirar uma pessoa, ou mudar a empresa, e a resposta perde-se | Repetir é um sucesso, e nada muda segunda vez |
| Repete | Retirar uma pessoa, e o mesmo pedido chega outra vez depois de ela voltar | `changed_meanwhile`, e fica na empresa |
| Repete | Pedir outro código para um convite, e retirar esse convite num ecrã antigo | Retira-se o convite com o código novo, que deixa de servir |
| Encontra | Convidar outra vez uma pessoa que está a entrar nesse momento | Espera por ela, e responde `user_code_taken` |
| Segue | A empresa muda de Lisboa para os Açores | A hora dos documentos seguintes anda para trás, sem aviso, porque a ordem é a de UTC |
| Repete | Cinco palavras-passe erradas seguidas | `too_many_attempts`, com o tempo de espera |
| Repete | Pedir o PDF outra vez | Já não é o original |
| Encontra | Um documento cujo papel foi escrito por uma versão mais nova do programa | `newer_document`. O documento está guardado, a empresa continua a emitir, e o PDF sai depois de atualizar |
| Repete | Gravar uma ficha, e a resposta perde-se | Repetir, com a revisão que se tinha, devolve a mesma ficha. Não cria outra |
| Repete | Gravar um rascunho, e a resposta perde-se | Repetir com a revisão que se tinha devolve o que ficou gravado, com a revisão nova |
| Repete | Apagar um rascunho, e a resposta perde-se | Repetir é um sucesso |
| Repete | Anular, e a resposta perde-se | Repetir dá a mesma anulação, e o documento também a mostra |
| Repete | Emitir, e a resposta perde-se | Repetir dá o mesmo documento, mesmo com o programa de assinatura parado |
| Segue | A sessão acaba entre a chegada do pedido e a resposta | A base de dados confere-a outra vez, e responde `signed_out` |
| Segue | Muda o papel de quem tem a sessão aberta, ou a pessoa sai | Conta logo no pedido seguinte |
| Segue | Mudam os dados da empresa com um rascunho aberto | O que se reviu continua a valer, e emite-se. O documento que já existe não muda |
| Segue | Passa a meia-noite entre rever e emitir um rascunho sem data | `draft_changed`. A pessoa vê a data nova antes de emitir |
| Segue | O relógio está atrasado em relação ao último documento | `needs_confirmation`, com o texto de cada aviso |
| Segue | O Postgres cai com a emissão a meio | `internal_error`, porque ninguém sabe. Quando voltar, repetir emite ou dá o documento que já existe |
| Segue | O programa de assinatura está parado | `signing_unavailable`. O número não se gasta, e o rascunho fica |
| Segue | O mesmo, ao passar um recibo, que não tem rascunho | `signing_unavailable`, e nada se grava. O ecrã guarda o que a pessoa escreveu e repete com o mesmo identificador |
| Encontra | Uma versão antiga do programa com a base de dados de uma mais nova, ao arrancar ou com ele já a correr | Só essa empresa não abre. Os registos dizem que se instale a versão mais nova, e nenhuma empresa fica marcada como parada |
| Encontra | Atualizar uma base de dados com recibos sem assinatura, de uma compilação para experimentar | `migrate` pára sem mudar nada, e diz o que fazer: muda-se o nome a essa base de dados e cria-se a empresa outra vez |
| Segue | Não se consegue ler o documento para responder | Nada se emite, e o número não se gasta |
| Segue | Um administrador retira a pessoa enquanto ela emite | Recebe o documento que emitiu, ou `not_found` e nada saiu |
| Segue | O relógio do servidor muda | As sessões e as tentativas usam a hora da base de dados. A verificação diária conta o tempo que passou |
| Acaba | Um documento foi alterado | Quem o pede recebe `company_stopped`, e a empresa pára. Os outros documentos continuam a ver-se |
| Encontra | Dois separadores a gravar o mesmo rascunho | A revisão diz qual está atrasado, e esse recebe `changed_meanwhile` |
| Encontra | Dois separadores a emitir o mesmo rascunho ao mesmo tempo | Sai um só documento, e os dois o recebem |
| Encontra | Dois separadores a criar a mesma ficha, com dados diferentes | Há uma só ficha, com os dados do primeiro. O outro recebe `changed_meanwhile` |
| Encontra | Dois separadores a mudar a mesma ficha | A revisão diz qual está atrasado, e esse recebe `changed_meanwhile`. O que o outro corrigiu fica |
| Encontra | Um rascunho que outra pessoa apagou | `draft_deleted`. Apagá-lo outra vez é um sucesso |
| Encontra | Um rascunho que outra pessoa emitiu | Abrir, gravar, validar ou apagar dá `draft_issued`. Emitir dá o documento dela |
| Encontra | Um rascunho, uma ficha ou uma lista de outra empresa | `signed_out` com o endereço da outra empresa, e `not_found` com o da sua, sem dizer se existe |
| Encontra | Gravar uma fatura por cima do rascunho de uma nota, ou o contrário | `invalid_fields`, com `other_draft`, e o rascunho fica como estava |
| Encontra | Outra nota saiu depois de alguém escolher creditar tudo | Emitir dá `draft_changed`, e a verificação diz o que já não cabe |
| Encontra | Uma nota numa série do sentido contrário | `invalid_fields` ao gravar, porque o rascunho não guarda o sentido |
| Chega | Recibo com vários erros: valor a mais, documento que não existe, pagamento que ainda não aconteceu | `invalid_receipt`, com todos e o lugar de cada um. `checkReceipt` diz os mesmos |
| Encontra | O que falta receber mudou depois de `checkReceipt` | `receipt_changed`, antes de qualquer outra recusa do conteúdo, e nada se emite |
| Encontra | A meia-noite passou entre `checkReceipt` e `issueReceipt` | sai com a data que a pessoa viu. Sem data, `required` em `date`, e nada se emite |
| Encontra | Fatura antiga com um cliente que hoje o código QR não aceita | `refused` em `problems`, na linha dessa fatura, e não um erro do servidor |
| Encontra | Quem ainda não escolheu a série | `not_found` ou `wrong_series`, com os problemas das datas e os avisos do dia de hoje |
| Repete | O mesmo recibo outra vez, ou duas vezes ao mesmo tempo | dá o mesmo recibo, e só há um |
| Repete | `checkReceipt` de um recibo que já foi emitido, porque a página se perdeu | `already_issued`, mesmo com o mesmo conteúdo. O ecrã lê-o com `getReceipt` |
| Encontra | Uma retenção de um documento que não está no recibo | `not_in_receipt`, na linha dela |
| Encontra | Imposto do selo com outro texto em vez do código da verba | `not_an_item`, na linha dele |
| Repete | O mesmo documento, valor recebido e dia noutro recibo | pede confirmação, com cada linha repetida |
| Encontra | Alguém descarrega o original com a página de anular aberta | `original_was_printed`, e nada se anula |
| Acaba | Anular um recibo sem motivo e sem confirmar o original | os dois erros de uma vez, como numa fatura |
| Encontra | Anular uma fatura com notas ou com recibos, ou uma nota com que outras contam | `has_notes`, `has_receipts` ou `has_later_notes`, e nada se anula |
| Encontra | A fatura já tem outra no lugar dela, ou os identificadores já serviram para outra coisa | `already_replaced`, e nada se emite |
| Encontra | A fatura nova e a nota já não são as que a pessoa viu, por exemplo porque outra pessoa creditou uma parte | `replacement_changed`, e nada se emite |
| Encontra | A fatura errada tem recibos ou notas de débito | `invalid_replacement`, com `receipts_stay` ou `debit_notes_of_other` |
| Segue | A assinatura falha entre a nota de crédito e a fatura nova | Não sai nenhuma, e nenhum número se gasta. Repetir emite as duas |
| Repete | `issueReplacement` outra vez, com os mesmos identificadores | os mesmos dois documentos |
| Encontra | Anular a nota de crédito enquanto a fatura nova conta | `has_replacement`, com o número dela |
| Encontra | Quem não é administrador tenta anular | `not_allowed` |
| Encontra | Quem só lê tenta gravar ou emitir | `not_allowed`, antes de qualquer outra recusa. Pode ler, listar e validar |
| Encontra | Uma versão sem os dados de quem a produz | `no_producer`, e nada se emite. Os documentos que já existem continuam a ver-se |
| Encontra | Documentos de um produtor fictício, ou uma compilação para experimentar numa base de dados que não é dela | Essa empresa não abre, e os registos dizem porquê |
| Encontra | Separador de antes de uma atualização | Um script que já não existe dá `not_found`, e nunca `index.html` |
| Encontra | Um proxy que muda o `Host` ou aproveita a ligação para outra pessoa | Não muda nada, e nada de um pedido passa para o seguinte |
| Repete | Mais pedidos do que cabem | `try_again`, e nada se faz |
| Segue | A ligação cai com a emissão a meio | A emissão acaba, e repetir o pedido dá o mesmo documento |
| Chega | Quem não é administrador nem só lê pede o SAF-T | `not_allowed`. De outra empresa, `signed_out`, porque a sessão só serve na sua |
| Encontra | Um mês sem documentos | `nothing_to_export`, com o que a AT pede nesse caso |
| Encontra | Um mês só com recibos, de faturas do mês anterior | Há ficheiro, com os recibos e o cliente. O ecrã tem de lembrar que a falta de faturas se diz à AT ([contrato](contrato.md)) |
| Encontra | Dois ficheiros SAF-T já a ser feitos, ou um da mesma empresa | O seguinte espera 2 segundos, e depois recebe `try_again` |
| Encontra | Oito ficheiros SAF-T ainda no disco, ou dois da mesma empresa | O mesmo |
| Chega | Quem não trabalha na empresa pede o SAF-T dela vezes sem conta | `not_found`, sem ocupar nenhum lugar dela |
| Encontra | Uma versão sem os dados de quem a produz, e documentos de outra que os tinha | `no_producer` ao exportar |
| Repete | Pedir o SAF-T outra vez, com o primeiro ainda a descarregar | `try_again` |
| Segue | Uma ligação lenta a descarregar o SAF-T | Tem um prazo que cresce com o ficheiro, e não ocupa os lugares de quem os está a fazer |
| Segue | O SAF-T demora mais de 55 segundos | `year_takes_too_long`, que manda pedir um mês de cada vez, ou `month_takes_too_long`, que manda avisar-te. O programa desiste. O registo da empresa não diz que houve ficheiro |
| Segue | O ficheiro não chega inteiro | O ecrã confere que chegou até ao fim do XML, e não guarda metade |
| Segue | O disco enche a meio do SAF-T | `internal_error`, os registos dizem porquê, e nada fica |
| Acaba | Quem pediu o SAF-T vai-se embora | A exportação acaba, fica no registo da empresa, e o ficheiro apaga-se |
| Acaba | O programa morre a meio do SAF-T | O arranque seguinte apaga o que ficou, mesmo sem Postgres |
| Segue | Ninguém lê os registos | Os pedidos continuam, e contam-se as linhas perdidas |
| Segue | Um pedido faz `panic` | `internal_error` nesse, e os outros continuam |
| Acaba | Retira-se um convite no momento em que alguém o usa | Espera, e responde `invitation_used` se a pessoa entrou |
| Acaba | O programa pára com a emissão a meio | Espera por ela e entrega a resposta |
| Acaba | O programa pára com um corpo que nunca mais chega | Não espera, porque nada começou |
| Acaba | O programa pára com a verificação dos documentos a meio | Interrompe-a e larga o Postgres, em 5 segundos no máximo. Só depois escreve `stopped` |

## O que isto não resolve

- **No Docker, `127.0.0.1` é só o próprio contentor.** Lá dentro é preciso `OPEN_FATURA_LISTEN=0.0.0.0:8080`. Cá fora, publica a porta só para a máquina, com `-p 127.0.0.1:8080:8080`: sem isso, [fica aberta a toda a gente](https://docs.docker.com/engine/network/port-publishing/), e sem HTTPS.
- **Os 64 lugares são de todas as empresas.** Cada pessoa só ocupa 8 em cada empresa, e cada empresa só ocupa 16. Mas quatro empresas com muita gente a fazer pedidos lentos ainda podem ocupar os das outras, que recebem `try_again`.
- **Um só endereço pode ocupar os 16 lugares sem sessão.** Enquanto isso durar, ninguém consegue entrar nem usar um código, e recebe `try_again`. Quem já entrou não é afetado, nem ao ver em que empresas entrou ou ao sair de todas. O limite por endereço do servidor web à frente ajuda, mas não o impede.
- **Uma versão antiga não abre a base de dados que uma mais nova já atualizou.** Só essa empresa deixa de abrir, com `company_unavailable`, e nada fica marcado como parado. Só nas versões com esta proteção: as de antes [param-na](#atualizar). Instala outra vez a versão mais nova. Voltar mesmo à antiga é [repor uma cópia](#repor-uma-cópia), a de antes do `migrate`, com tudo o que isso obriga. As faturas emitidas depois dela já podem estar com os clientes, e têm de ser recuperadas pelos duplicados, uma a uma.
- **Uma imagem do disco posta de volta não se nota**, nem uma cópia dos ficheiros do Postgres que arranque como se nada fosse. [As outras cópias](#repor-uma-cópia) sim. Só um registo fora da máquina o resolvia, e ainda não há.
- **Os documentos emitidos depois de uma cópia ainda não se recuperam no programa.** A base de dados já [sabe recuperar faturas](base-de-dados.md#recuperar-uma-fatura-que-a-cópia-perdeu), mas faltam o ecrã, o PDF, as notas e os recibos. O Despacho manda integrá-los a partir dos duplicados, em séries próprias ([2.5.2](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Despacho_n%C2%BA_8632_2014_03_07.pdf)). Sem isso, repor uma cópia ainda não serve para faturas verdadeiras.
- **Atualizar tem alguns segundos sem programa.** O que já começou acaba, mas os pedidos novos não têm quem os receba. Com `lb_try_duration`, o Caddy fica com eles e volta a tentar. O nginx responde `502`. Para o evitar, se a versão nova não mudar as tabelas, arranca-a noutra porta, muda o `proxy_pass`, [recarrega a configuração](https://nginx.org/en/docs/control.html) e só depois pára a antiga. Se for preciso correr o `migrate`, isto não serve: pára a antiga primeiro, e segue [os passos por ordem](#atualizar).
- **Ninguém sai de uma empresa por sua vontade.** Só um administrador retira alguém. Um contabilista que deixou um cliente tem de lho pedir, e continua a ver a faturação até lá. O único administrador nem isso pode fazer.
- **Um gabinete com vários colegas e muitos clientes convida-os um a um.** Não há grupos: cinco colegas e quarenta clientes são duzentos convites, e outros tantos passos quando um colega sai. Partilhar uma conta não é solução, porque deixa de se saber quem fez o quê, e retirar uma pessoa retirava todas.
- **A lista de empresas de uma pessoa só tem aquelas em que entrou neste browser**, com o nome, o NIF, o código e o papel. Não diz quais estão paradas: só se vê ao abrir cada uma.
- **Quem trabalha em muitas empresas entra uma a uma**, com uma palavra-passe em cada. [É a nossa leitura do que a AT exige](duvidas-at.md) (4.4).
- **Uma empresa muito grande pode não conseguir exportar.** Cada exportação confere primeiro todos os documentos da empresa, e não só os do período. Os 55 segundos chegam ao fim perto destes números de documentos, contados desde o primeiro ano:

  | O que se pede | Servidor pequeno | Máquina rápida |
  |---|---|---|
  | Um ano que tenha todos os documentos da empresa | 125 mil | 300 mil |
  | Um mês com poucos | 250 mil | 650 mil |

  **Para saberes se estás perto, vê quanto demora um mês.** Se já leva 30 segundos, muda de máquina antes de a empresa crescer mais. Os registos dizem o tempo de cada pedido, na linha que tem `/saft`.

  **São contas em proporção, arredondadas para baixo, e não medidas.** Num servidor ocupado falha antes. Saíram daqui:

  - **O servidor pequeno** é uma máquina do GitHub (AMD EPYC 9V74), com o Postgres e o programa dentro dos mesmos limites e mais nada a correr. Medida a 30 de dezembro de 2026, em três rondas, com 1% de diferença entre elas:

    | Limites | Documentos | Conferir | Um mês | O ano inteiro |
    |---|---|---|---|---|
    | 2 processadores e 2 GB | 100 mil, com 8 mil no mês | 15,6 s | 19,0 s | 41,3 s |
    | 1 processador e 1 GB | 50 mil, com 4 mil no mês | 8,9 s | 10,4 s | 21,8 s |

    Em proporção, os dois dão quase o mesmo limite.
  - **A máquina rápida** é um MacBook com M5 Pro. As contas dela partem de [medições](base-de-dados.md#conferir-a-cadeia) mais pequenas, ou com ele ocupado: cerca de 18 segundos por 100 mil documentos para o ano, e 8 para um mês com poucos.

  **Quem passar do limite do ano** recebe `year_takes_too_long`, e tira-o mês a mês. Mas cada mês também confere tudo. **Quem passar do limite do mês** recebe `month_takes_too_long`, e nesse servidor nunca tem o ficheiro. Vê-se nos registos, em `the file took too long, and was given up`. Por agora, a saída que conhecemos é uma máquina mais rápida, por isso muda antes de lá chegar. Falta separar o pedido em dois, um para preparar o ficheiro e outro para o descarregar.
- **O contabilista ainda não tem tudo o que precisa no SAF-T.** O ecrã não mostra os totais do período, para os conferir com o ficheiro. Não diz que períodos já foram exportados, embora a empresa o tenha registado, nem o que mudou desde então, como uma fatura anulada depois. E um trimestre são três pedidos.
- **`training` diz hoje duas coisas que vão deixar de ser a mesma:** que o programa não tem certificado, e que os documentos são para aprender a usá-lo. Um programa certificado também tem um modo de formação ([Despacho n.º 8632/2014](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Despacho_n%C2%BA_8632_2014_03_07.pdf), 1.5). O nome e os avisos do SAF-T dependem da primeira, por isso têm de se separar antes da certificação. O aviso que vai dentro do ficheiro já se decide pelo número do certificado (`servidor/src/mode.rs`), e o nome e o ecrã por `training`. Hoje dizem sempre o mesmo. Ao separá-los, os três têm de passar a depender do certificado, ou um ficheiro podia avisar no nome e não lá dentro.
- **O SAF-T não leva faturas trazidas de outro programa**, porque ainda não se podem importar. Quando puderem, têm de sair neste ficheiro (Despacho, 2.6.6; [dúvida 6.4](duvidas-at.md)).
- **Parar o programa corta os ficheiros que estão a sair**, ao fim de 5 segundos. Quem os esperava pede outra vez.
- **`/health` não vê a base de dados.** Quem o vigia não sabe por ele se é possível emitir.

## O que falta ligar

Cada pedido tem o seu lugar em `answer`, em `app.rs`. Um que falte não compila. Ao ligar um, o teste `every_request_of_the_contract_has_an_answer` tem de passar a esperar a resposta dele. Os `expect(dead_code)` deixam de compilar quando já não fazem falta.

Todos os pedidos estão ligados. Falta ainda:

- [os dados do produtor](#quem-produz-o-programa), sem os quais nada se emite;
- mostrar nos ecrãs [com quem falar](contrato.md#com-quem-falar). O servidor já o diz, mas os textos ainda só dizem "quem gere este programa";
- um contacto de quem mantém o programa, que não seja público, para onde enviar a [descrição de uma empresa parada](#descrever-uma-empresa-parada);
- quando uma empresa volta a abrir, gravar logo o que se escreveu entretanto. Por agora, só se grava ao mexer no rascunho, ao rever ou ao ir à lista;
- avisar do mês também quando a descrição tem o número de um contrato ou de uma proposta. "Contrato n.º 11/2026 - dezembro", repetido em janeiro, não dá aviso nenhum;
- experimentar os ecrãs com um gestor de palavras-passe a sério, com duas empresas onde a mesma pessoa tem o mesmo nome. Todas ficam no mesmo endereço, e ele pode propor numa a palavra-passe da outra. Se o fizer, juntar o NIF ao nome no campo que ele guarda não chega: ao entrar, devolvia os dois juntos, e o servidor só espera o nome;
- recuperar para o programa as faturas passadas em impressos enquanto ele não podia emitir (Despacho, 2.4);
- a chave de quem assina os relatos, sem a qual nenhuma empresa parada [volta a abrir](#reabrir-uma-empresa-parada). A lei só o permite depois de o produtor fazer o relato técnico, que se envia à AT pelo e-Balcão ([dúvida 4.5](duvidas-at.md)).
