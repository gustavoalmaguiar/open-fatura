# Serviços externos

O que o programa tem de oferecer para que outros serviços trabalhem com ele sem o alterar. Vale para os [nossos serviços pagos](../README.md#o-que-é-aberto-e-o-que-é-pago), para quem o desenvolve e para quem faz uma integração. **Nada disto está feito**, exceto onde se diz o contrário.

## A fronteira

- Um serviço externo é outro programa, noutro processo. Fala com a aplicação só pela API pública e pelos webhooks.
- Nunca abre a base de dados nem o socket da assinatura. Quem abre esse socket consegue assinar documentos.
- Não usa `servidor/`, `assinatura/` nem `web/` como biblioteca.
- Os nossos serviços não têm atalhos. Se um pedido não existir na API pública, junta-se à API pública.
- **A aplicação não vende nem anuncia os nossos serviços pagos.** Contratam-se fora dela. Para o Cyber Resilience Act, um programa gratuito que serve para vender outros serviços através dele pode estar a ser colocado no mercado, com as obrigações de um fabricante. Num dos exemplos da Comissão, uma VPN de código aberto que deixa pagar servidores adicionais é considerada colocada no mercado ([C/2026/6013](https://eur-lex.europa.eu/legal-content/PT/TXT/?uri=OJ:C_202606013), ponto 54, exemplo 15, lido a 27 de dezembro de 2026). **Dúvida:** o texto não diz se basta vender fora da aplicação. É a nossa leitura do ponto 56, que deixa de fora os serviços opcionais contratados à parte.

## O que a API faz

- **Faz:** ler e alterar as fichas de clientes e artigos, criar e alterar rascunhos, ler documentos e exportar o SAF-T.
- **Não faz:** emitir nem anular. A base de dados só aceita as duas coisas com a sessão de uma pessoa. Uma anulação não se desfaz, só um administrador a pede e tem de confirmar que o original não ficou com o cliente. Por isso, fica na aplicação.

## O que a API precisa

O que falta:

| Requisito | Porquê |
|---|---|
| Credenciais por empresa, que se podem revogar, cada uma só com as permissões escolhidas. Tem de haver uma que só leia fichas e escreva rascunhos. Exportar o SAF-T é uma permissão à parte | Hoje só há pessoas, com três papéis. Exportar também exige a sessão de uma pessoa (`servidor/src/saft.rs`), por isso falta outro caminho para a API |
| Ler séries, clientes e artigos com uma credencial | Um rascunho aponta para fichas que já existem. Já se procuram, criam e alteram, mas só com a sessão de uma pessoa |

O que o servidor já faz, à espera da API. O desenho está em [base-de-dados.md](base-de-dados.md#rascunhos):

| Requisito | Como |
|---|---|
| Guardar quem criou o rascunho, e se foi uma pessoa ou um serviço | O nome fica no rascunho e, depois de emitido ou apagado, em `deleted_drafts`. Vem da sessão, e nunca do pedido. O de um serviço virá da credencial, quando houver: até lá, só pessoas escrevem rascunhos |
| Validar um rascunho sem o emitir | `check_draft` devolve todos os problemas, com um código que não muda, a linha e o campo. Os avisos vêm à parte |
| Recusar à entrada valores que não sejam decimais exatos em texto | Um número em JSON, `NaN` ou `1e3` são recusados ao gravar. A base de dados também recusa `NaN` e infinitos |
| Não gravar por cima de outra pessoa | Quem altera ou apaga um rascunho, ou altera uma ficha, diz a revisão que tinha. Se for antiga, recebe a atual. Repetir o mesmo pedido resulta |
| Repetir um pedido sem criar dois rascunhos, nem trazer de volta um que foi apagado | Quem cria escolhe o identificador. Um rascunho apagado ou emitido não volta |
| Uma conta da base de dados que escreva rascunhos sem ler documentos | Grava e apaga rascunhos de faturas, sempre com a sessão de uma pessoa. As regras de sessão das tabelas são só para a conta da aplicação, por isso quem cria outra dá-lhe as mesmas. Abrir rascunhos, listá-los ou escrever uma nota já precisa de ler documentos. A conta de um serviço, sem pessoa, fica para quando houver credenciais |

**A revisão, e não a impressão digital.** Esta página pedia a impressão digital para alterar um rascunho. Mas ela muda quando se corrige a ficha de um cliente ou de um artigo, e isso daria um conflito sem ninguém ter mexido no rascunho. A impressão digital continua a ser precisa para emitir, porque aí conta tudo o que a pessoa viu.

## O que precisa quem aloja

- **Uma base de dados por empresa.** A AT não admite bases de dados nem tabelas partilhadas entre empresas, e pede que se entre em cada uma em separado ([dúvida 4.4](duvidas-at.md)). Cada empresa já tem a sua, que `create-company` cria e `migrate` atualiza. Falta o programa servir várias, e verificar e copiar cada uma.
- **Um programa que se instala e se configura.** O [programa que responde aos ecrãs](servidor-http.md) já se configura e já deixa entrar as pessoas, mas ainda não emite. Falta também montá-lo de raiz no alojamento do produtor, que é o único que prevemos.
- **Modo real por configuração.** Depois da certificação, o código publicado tem de servir para faturas reais sem se alterar, com duas partes à parte ([pedido 2](duvidas-at.md)): a assinatura, que a AT diz que não se disponibiliza, e as fontes dos modelos das faturas, que na nossa leitura também não. Só o alojamento do produtor o pode ligar, porque a AT não aceitou a assinatura remota ([dúvida 1.1](duvidas-at.md)). O programa tem de recusar uma chave que não seja a do produtor: o número do certificado é público, e qualquer pessoa consegue criar uma chave. Sem essa chave, o programa nunca emite documentos reais. Quem o desenvolve só usa dados inventados. O modo de formação passa a ser uma parte do programa certificado, e não uma forma de o usar sem certificado ([dúvida 6.1](duvidas-at.md)). Hoje, a base de dados só aceita séries de formação.
- **Verificar todas as empresas uma vez por dia.** O [programa](servidor-http.md#sem-ninguém-pedir) já o faz, ao arrancar e depois todos os dias, com a conta `open_fatura_checks`. Essa conta não serve para cópias de segurança, porque só lê uma parte das tabelas.
- **Uma conta só para criar empresas e recuperar acessos.** Hoje, as duas coisas fazem-se com a conta dona das tabelas, que também pode desligar as proteções. Quem aloja não a devia usar todos os dias.
- **Voltar a abrir uma empresa** que parou por falha de integridade, com um comando que deixe registo.
- **Cópias de segurança e recuperação** (Despacho n.º 8632/2014, pontos 2.5 e 3.1.2).
- **Exportar tudo.** O SAF-T só leva os documentos emitidos e as fichas que eles usam. Quem sai também leva o resto.

## O que não vai existir

- **Emissão automática.** A AT não a aceitou ([dúvida 1.3](duvidas-at.md)). Um serviço externo cria rascunhos, e uma pessoa emite-os na aplicação.

## Por decidir

- **Onde se guardam as despesas.** A base de dados só conhece documentos de venda. Sem isso, um serviço que leia despesas não tem onde as gravar.
- **Assinar noutra máquina.** O servidor só fala com o programa de assinatura por um socket Unix, que não sai da máquina. A AT não aceitou que o servidor de um cliente peça a assinatura ao produtor, nem a chave na nuvem que essa proposta incluía ([dúvidas 1.1 e 1.2](duvidas-at.md)). Entre duas máquinas do produtor, não lhe perguntámos. Por agora, fica na mesma máquina.
