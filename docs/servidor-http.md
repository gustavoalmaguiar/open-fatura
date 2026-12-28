# O programa que responde aos ecrãs

Está em [`servidor/http`](../servidor/http/src/app.rs) e chama-se `open-fatura`. Recebe os pedidos do [contrato](contrato.md) e serve os ficheiros dos ecrãs. **Ainda não faz nada do que lhe pedem:** lê e confere cada pedido e depois responde `internal_error`, porque as pessoas, os rascunhos e os documentos ainda não estão ligados. O que falta está [no fim](#o-que-falta-ligar).

## Experimentar

Ainda não serve para faturar: o programa não está certificado pela AT e não emite nada.

```sh
cargo build --locked --profile servidor -p open-fatura-servidor-http
OPEN_FATURA_ORIGIN=http://localhost:8080 target/servidor/open-fatura serve
```

| Variável | O que é |
|---|---|
| `OPEN_FATURA_ORIGIN` | O endereço que as pessoas abrem, como `https://faturas.exemplo.pt`. Obrigatório. Sem HTTPS, só aceita `http://localhost` |
| `OPEN_FATURA_LISTEN` | Onde espera pelos pedidos. Se faltar, `127.0.0.1:8080` |
| `OPEN_FATURA_SCREENS` | A pasta com os ecrãs. Se faltar, não os serve |

Uma variável começada por `OPEN_FATURA_` que o programa não conheça é recusada, para um engano no nome não passar em silêncio. Só não contam as que o [Kubernetes cria](https://kubernetes.io/docs/concepts/services-networking/service/#environment-variables) para um serviço chamado `open-fatura`, como `OPEN_FATURA_PORT=tcp://10.0.0.11:80`. Se houver outros serviços com nomes começados por `open-fatura-`, põe [`enableServiceLinks: false`](https://kubernetes.io/docs/tutorials/services/connect-applications-service/#accessing-the-service) no pod, e ele deixa de as criar.

**Em `http://localhost`, usa o Chrome, o Edge ou o Firefox.** O Safari [não guarda aí um cookie `Secure`](https://bugs.webkit.org/show_bug.cgi?id=232088), e ninguém consegue entrar. Com HTTPS não há este problema.

**Para parar**, `SIGTERM` ou Ctrl-C. Deixa de aceitar pedidos, espera que acabe tudo o que já tinha começado e só depois sai. Não há limite para essa espera: quem o gere pode ter um, e deve dar-lhe pelo menos um minuto. O Docker, por omissão, só dá [10 segundos](https://docs.docker.com/reference/cli/docker/container/stop/). Mesmo que o matem a meio de uma emissão, a base de dados grava tudo ou nada.

`GET /health` diz só que o programa está vivo. Não pergunta nada à base de dados, ou quem o vigia reiniciava-o sem razão.

## O servidor web à frente

É ele que trata do HTTPS, sem o qual o browser não guarda a sessão. O programa não acredita em nada do que ele acrescenta, como `X-Forwarded-For`, nem usa o `Host`.

O programa tem os seus próprios limites para ligações, pedidos, memória e tempo, e não depende dele para continuar de pé. O que só ele pode fazer é limitar os pedidos **por endereço**, para uma pessoa não gastar os lugares das outras. Experimentámos estas duas configurações, sem a parte do HTTPS, com o nginx 1.30.9 e o Caddy 2.11.9.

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
    }
}
```

- **Tamanho:** por omissão, o nginx recusa [mais de 1 MB](https://nginx.org/en/docs/http/ngx_http_core_module.html#client_max_body_size), e um rascunho com 2000 linhas pode passar disso. Com 16 MB, quem recusa é o programa, que diz porquê.
- **Tempos:** com o nginx à frente, são os dele que contam para quem está na internet. Recebe o pedido inteiro [antes de o passar](https://nginx.org/en/docs/http/ngx_http_proxy_module.html#proxy_request_buffering), sem prazo total, desde que o envio não pare [60 segundos](https://nginx.org/en/docs/http/ngx_http_core_module.html#client_body_timeout). O [`send_timeout`](https://nginx.org/en/docs/http/ngx_http_core_module.html#send_timeout) é o de quem lê devagar: de origem são 60 segundos, e aqui os 3 minutos do programa. Não baixes `proxy_read_timeout` dos 60 segundos: depois de receber o pedido, o programa responde em 55, e assim a pessoa recebe o `support_id`.
- **Pedidos por endereço:** [`limit_req`](https://nginx.org/en/docs/http/ngx_http_limit_req_module.html). Um escritório inteiro costuma sair pelo mesmo endereço, por isso não apertes muito.

### Caddy

```caddyfile
{
	log default {
		format filter {
			request>uri regexp \?.* ""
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
		}
	}
}
```

- **Tamanho:** a documentação do Caddy [não indica um limite](https://caddyserver.com/docs/caddyfile/directives/request_body) por omissão.
- **Tempos:** com o Caddy à frente, também contam [os dele](https://caddyserver.com/docs/caddyfile/options#timeouts). Os 2 minutos de `read_body` são os que o programa dá a um rascunho. Com 30 segundos em `read_body_idle`, quem recusa um envio parado é o programa, que diz porquê. O `write_idle` é o de quem lê devagar: de origem é 1 minuto, e aqui os 3 do programa.
- **Pedidos por endereço:** o Caddy de origem não o faz. Há um [módulo à parte](https://github.com/mholt/caddy-ratelimit), que não é oficial.

### As pesquisas nos registos dele

Uma pesquisa leva no endereço o nome ou o NIF que a pessoa escreveu. O nginx [grava os endereços completos](https://nginx.org/en/docs/http/ngx_http_log_module.html) por omissão, e o Caddy também, [se lhe pedirem registos](https://caddyserver.com/docs/caddyfile/directives/log). As configurações acima tiram a parte da pesquisa.

No Caddy, é preciso o filtro nos dois sítios. O do endereço trata dos registos de acesso, e o [`log default`](https://caddyserver.com/docs/caddyfile/options#log) trata dos erros, que também levam o endereço: por exemplo, quando o programa está parado.

**No nginx, isso não chega ao `error_log`**, que escreve o pedido completo quando o programa não responde, e não tem um formato que se escolha. Não se consegue tirar. Trata esse ficheiro como dados de clientes: pouca gente a lê-lo, e apagado cedo.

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
| Há um cookie de sessão com a forma certa, nos pedidos que podem responder `signed_out` | `signed_out` |
| `If-Match: "3"` ou `If-None-Match: *`, e nunca os dois | `precondition_required` ou `invalid_request` |
| O corpo não passa de 2 MB num rascunho, que chega para 2000 linhas, e de 64 KB no resto | `too_large` |
| O corpo é o do contrato, e não há corpo nem parâmetros onde ninguém os lê | `invalid_request` |
| Nas pesquisas, `limit` vai de 1 a 200, nada se repete e não há U+0000 | `invalid_request` |
| O corpo chega em 30 segundos. O de um rascunho tem 2 minutos, e não pode parar mais de 15 segundos | `try_again` |
| Há menos de 128 rascunhos a chegar e memória para este, e menos de 64 pedidos a ser respondidos | `try_again` |

- **Um pedido que começou acaba sempre**, mesmo que a ligação caia ou que a pessoa desista. Ao fim de 55 segundos sem resultado, a resposta é `internal_error`, mas o trabalho continua.
- **Um corpo recusado lê-se até ao fim**, até 16 MB, sem o guardar. Sem isso, o browser ainda estava a enviar quando a ligação fechava, e a pessoa nunca sabia o motivo.
- **Cada ligação tem memória para um corpo de 64 KB**, que nunca espera pelos outros. O que um rascunho tiver a mais sai de 64 MB que todos partilham.
- **A velocidade mínima para gravar um rascunho** depende do tamanho. Um normal, com 2000 linhas, tem cerca de 500 KB e passa a 5 KB por segundo. Com 200 letras em cada linha, precisa de 11, e os 2 MB inteiros precisam de 18. O ecrã desiste mais cedo, ao fim de [minuto e meio](contrato.md#quando-a-resposta-se-perde), por isso pede um pouco mais: 6 KB por segundo no rascunho normal.
- **Uma ligação fecha-se se a resposta não avançar durante 3 minutos.** Quem lê a menos de cerca de 3 KB por segundo pode ser cortado: o sistema de quem lê só diz que tem espaço de tempos a tempos. Medimo-lo em macOS. Com um servidor web à frente, conta [o prazo dele](#o-servidor-web-à-frente).
- **Os limites estão em `Limits`**, em `serve.rs`, com a razão de cada um.
- **`405` não existe:** um método errado é `not_found`, porque o contrato não tem outro código.
- **Fora disto fica o que nem chega a ser HTTP:** o hyper responde `400` ou `431` sem corpo, ou fecha a ligação.

### Sessão

O cookie chama-se `__Host-session` e leva `Secure`, `HttpOnly`, `SameSite=Lax` e `Path=/`. Com [este prefixo](https://developer.mozilla.org/docs/Web/HTTP/Reference/Headers/Set-Cookie), o browser recusa um que venha de outro nome do mesmo domínio. Com `Strict`, quem abrisse uma ligação recebida por email parecia não ter entrado. A proteção contra outros sites é a de cima, que segue a [OWASP](https://cheatsheetseries.owasp.org/cheatsheets/Cross-Site_Request_Forgery_Prevention_Cheat_Sheet.html): compara com o endereço configurado e recusa quando os dois cabeçalhos faltam.

### Registos

Vão para a saída de erros, uma linha por pedido, sem a hora, que quem os guarda acrescenta:

```text
292aa19f-fa77-4cf2-8748-33c394cbf9e0 POST /app/session 500 InternalError 0 ms: not connected yet: people and sessions
```

O primeiro valor é o `support_id` de um erro interno. O endereço é o da tabela, com `{company}` e `{id}` em vez dos valores. **Nada do que veio num pedido vai para os registos.** As funções de `log.rs` só aceitam textos do próprio programa ou da configuração, por isso uma mensagem do Postgres, que pode trazer a linha recusada com os dados de um cliente, não passa. De um `panic` fica só o ficheiro e a linha.

Se ninguém conseguir usar o programa e os registos tiverem `OtherSite`, o endereço em `OPEN_FATURA_ORIGIN` pode não ser o que as pessoas abrem. A linha acaba com o que o programa esperava: `expected https://faturas.exemplo.pt`.

Os pedidos nunca esperam pelos registos. Se quem os guarda deixar de ler, ficam em fila até 10 000 linhas. As seguintes perdem-se, e uma linha diz quantas foram.

## Os ecrãs

Lê-os da pasta ao arrancar e ficam em memória. Nenhum endereço consegue abrir outro ficheiro, e atualizar a pasta não mistura duas versões: é preciso reiniciar. Um endereço que não é de um ficheiro recebe `index.html`, e um ficheiro que não existe recebe `not_found`. O que está em `/assets/` fica no browser para sempre, e tem de ter um resumo do conteúdo no nome, como faz o Vite.

A política de segurança (`Content-Security-Policy`) só deixa correr ficheiros do próprio endereço, sem scripts nem estilos escritos na página. Quem puser o motor em WebAssembly nos ecrãs tem de juntar `'wasm-unsafe-eval'`.

## Dependências

| Crate | Licença | Porquê |
|---|---|---|
| `axum` 0.8.9 | MIT | Os endereços |
| `hyper` 1.13.1 e `hyper-util` 0.1.22 | MIT | Já vêm com o axum. O `axum::serve` não limita as ligações nem o tempo dos cabeçalhos |
| `form_urlencoded` 1.2.3 | MIT ou Apache-2.0 | Lê as pesquisas. Já vinha com o `sqlx` |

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
| Chega | Quem pede e não lê a resposta | A ligação fecha |
| Chega | Um rascunho por uma rede lenta | Tem 2 minutos, se não parar. Um que já foi recusado tem 30 segundos |
| Chega | Rascunhos lentos em muitas ligações | Só 128 ao mesmo tempo, das 512 ligações. O seguinte recebe `try_again` |
| Chega | Metade de um pedido, e a ligação cai | Nada se faz |
| Chega | `../`, ficheiros escondidos e ligações simbólicas na pasta dos ecrãs | Nunca se servem |
| Encontra | Dois separadores, com empresas diferentes | A empresa vai no endereço |
| Encontra | Dois separadores no mesmo rascunho | A revisão diz qual está atrasado |
| Encontra | Separador de antes de uma atualização | Um script que já não existe dá `not_found`, e nunca `index.html` |
| Encontra | Um proxy que muda o `Host` ou aproveita a ligação para outra pessoa | Não muda nada, e nada de um pedido passa para o seguinte |
| Repete | Mais pedidos do que cabem | `try_again`, e nada se faz |
| Segue | A ligação cai com a emissão a meio | A emissão acaba, e repetir o pedido dá o mesmo documento |
| Segue | Ninguém lê os registos | Os pedidos continuam, e contam-se as linhas perdidas |
| Segue | Um pedido faz `panic` | `internal_error` nesse, e os outros continuam |
| Acaba | O programa pára com a emissão a meio | Espera por ela e entrega a resposta |
| Acaba | O programa pára com um corpo que nunca mais chega | Não espera, porque nada começou |

## O que isto não resolve

- **No Docker, `127.0.0.1` é só o próprio contentor.** Lá dentro é preciso `OPEN_FATURA_LISTEN=0.0.0.0:8080`. Cá fora, publica a porta só para a máquina, com `-p 127.0.0.1:8080:8080`: sem isso, [fica aberta a toda a gente](https://docs.docker.com/engine/network/port-publishing/), e sem HTTPS.
- **Os 64 lugares são de todas as empresas.** Uma que faça muitos pedidos lentos pode ocupar os das outras, que recebem `try_again`. O limite por endereço ajuda, mas não separa empresas.
- **Atualizar tem alguns segundos sem programa.** O que já começou acaba, mas os pedidos novos não têm quem os receba. Com `lb_try_duration`, o Caddy fica com eles e volta a tentar. O nginx responde `502`. Para o evitar, arranca a versão nova noutra porta, muda o `proxy_pass`, [recarrega a configuração](https://nginx.org/en/docs/control.html) e só depois pára a antiga.
- **`/health` não vê a base de dados.** Quem o vigia não sabe por ele se é possível emitir.

## O que falta ligar

Cada pedido tem o seu lugar em `answer`, em `app.rs`. Um que falte não compila. Ao ligar um, o teste `every_request_of_the_contract_has_an_answer` tem de passar a esperar a resposta dele. Os `expect(dead_code)` deixam de compilar quando já não fazem falta.

| Pedidos | O que falta |
|---|---|
| Entrar, sair, sessão, palavra-passe e códigos | Chamar `Access`, que já faz tudo isto. O cookie já se escreve com `Session::start` e `Session::end` |
| Tudo dos recibos, e `listOutstanding` | Os recibos, que o servidor ainda não tem |
| `getCompany`, `listSeries` | Funções que os leiam para quem tem sessão |
| `listCustomers`, `getCustomer`, `listProducts`, `getProduct` | Funções que procurem e leiam as fichas |
| `saveCustomer`, `saveProduct` | Chamar `Issuer::change_customer` e, se a ficha não existir, `create_customer`, como diz o [contrato](contrato.md#regras). Nos artigos é igual. Já pedem a sessão |
| `listDrafts`, `getDraft`, `saveDraft`, `deleteDraft` | Chamar `list_drafts`, `open_draft`, `save_draft` e `delete_draft`, do `Issuer`. Já pedem a sessão |
| `checkDraft` | Uma função que diga o que falta a um rascunho sem o emitir |
| `listDocuments` | Chamar `Issuer::list_documents`, que já pede a sessão. Falta calcular `outstanding` e `to_return` de cada um |
| `getDocument` | Uma função que leia e confira um documento, sem ser preciso emiti-lo outra vez, e que calcule `outstanding` e `to_return` |
| `issueDraft` | Chamar `Issuer::issue`, que já pede a sessão e já diz se o rascunho foi apagado. A resposta também leva `outstanding` e `to_return`: ao repetir o pedido, a fatura já pode ter recibos ou notas |
| `printDocument` | O programa que faz o PDF, na configuração. `Issuer::print` já pede a sessão |

E também:

- a ligação à base de dados, o programa de assinatura e as chaves, na configuração;
- os dados do produtor, que são os de quem faz o programa. Quem o instala não os pode trocar pelos da sua empresa, por isso não são uma variável como as outras;
- conferir todos os documentos ao arrancar e uma vez por dia, e apagar as entradas antigas;
- um máximo de memória e de lugares por sessão, quando as sessões forem conferidas;
- dizer nos registos porque falhou a base de dados, só com o código do erro (`SQLSTATE`) e o nome da regra. Nunca com o `Debug` do erro, que traz a linha recusada;
- fechar as ligações à base de dados depois de `serve`.
