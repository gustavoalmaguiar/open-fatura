# Dúvidas por esclarecer com a AT

Os textos oficiais não respondem a estas perguntas ou deixam mais do que uma leitura. Onde diz "Por agora", está a escolha que o projeto faz enquanto não houver resposta, ou enquanto a resposta não chegar para decidir. Onde diz "Lemos", a conclusão é nossa, e não da AT. Muitas ainda não têm código.

| Pedido | Tema | Estado |
|---|---|---|
| 1 | Chave privada e API | Respondido a 28 de dezembro de 2026: não |
| 2 | Código aberto | Respondido a 28 de dezembro de 2026, em parte |
| 3 | Arredondamento e ordem dos documentos | Respondido a 28 de dezembro de 2026. A 3.7 está por enviar |
| 4 | Horas, falhas e cópias de segurança | Respondido a 28 de dezembro de 2026, menos a 4.6. Da 4.7 à 4.12, por enviar |
| 5 | Credenciais, acessos, modelos de impressão e recibos | Respondido a 28 de dezembro de 2026, em parte. Da 5.7 em diante, por enviar |
| 6 | Modo de formação e ficheiros da AT | Respondido a 28 de dezembro de 2026, em parte. Da 6.7 à 6.13 e da 6.15 à 6.19, por enviar |
| 7 | Notas de crédito e de débito | Por enviar |

**O que as respostas mudam, e ainda não está feito:** séries novas se mudar quem produz o programa (6.14). E nada se abre ao público antes da certificação (6.1).

**Por enviar não quer dizer que se vá enviar.** A AT respondeu que cabe ao produtor interpretar as normas, com competências próprias ou apoio especializado. As dúvidas que restam vão primeiro a um especialista.

**Quando chegar uma resposta**, escreve aqui a data e o que muda, e corrige o código no mesmo pull request ou num issue ligado. Não publiques nomes, NIF nem o número do pedido.

**Quando encontrares uma dúvida nova**, junta-a aqui com o artigo da lei e a escolha provisória. Se já houver código, deixa também um comentário no sítio.

Nas perguntas, "Despacho" é o [Despacho n.º 8632/2014](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Despacho_n%C2%BA_8632_2014_03_07.pdf) e "Portaria" é a [Portaria n.º 363/2010](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Portaria_363_2010.pdf).

## Pedido 1: chave privada e API

A AT respondeu a 28 de dezembro de 2026: "nenhuma das propostas colhe provimento". Não disse porquê, nem citou artigos. O pedido propunha a assinatura remota (1.1), com a chave num equipamento na nuvem (1.2), e a emissão sem uma pessoa a confirmar (1.3). Lemos a resposta como um não às três.

**1.1. Quem instala o programa no próprio servidor pode pedir a assinatura a um serviço do produtor?** A Portaria exige uma chave que só o produtor conheça (artigo 3.º, alínea b)). O Despacho exige que esteja protegida no software (3.1.4 e 4.3).
**A AT não aceitou.** Uma instalação própria só serve para desenvolver o programa, com dados inventados. Só no alojamento do produtor prevemos faturas reais, com o código publicado aqui e, à parte, a assinatura e os modelos (pedido 2). A resposta ao pedido 2 vai no mesmo sentido: quem usa a aplicação não pode ter acesso de administrador do sistema (root). Lemo-lo como o administrador da máquina, e quem instala no próprio servidor tem esse acesso.

**1.2. A chave pode estar num equipamento criptográfico de um fornecedor na nuvem?**
**A AT não aceitou a proposta de que isto fazia parte.** Não é claro se recusa também o equipamento em si, quando é o produtor a alojar. Por agora, não se usa: o programa de assinatura lê a chave de um ficheiro, na mesma máquina.

**1.3. O programa pode emitir sozinho uma fatura pedida por API, segundo regras definidas antes por um utilizador?** Uma resposta da administração fiscal de 2010 diz que a fatura é confirmada "pela aplicação e não pela API", mas não diz se tem de ser por uma pessoa.
**A AT não aceitou.** A API só cria rascunhos, e é uma pessoa que os emite na aplicação.

**1.4. Se puder, que utilizador fica no campo `SourceID` do SAF-T?**
Deixou de se pôr. É sempre o código de uma pessoa: a que emitiu o documento e, no estado de um documento anulado, a que o anulou.

## Pedido 2: código aberto

A AT respondeu a 28 de dezembro de 2026, com dois documentos em anexo. Sobre programas de código aberto, disse:

- **Root:** "o utilizador Administrador do sistema (root) é o produtor do software, não devendo ser disponibilizado o acesso ao utilizador da aplicação".
- **Modelos:** "os relatórios (faturas e demais documentos fiscalmente relevantes), são disponibilizados em versão compilada, não sendo distribuídas as 'fontes'".
- **Aviso:** onde se disponibilizar o código, diz-se que "as versões disponíveis para download (compilada e respetivas fontes) não estão certificadas".
- **Assinatura:** "o módulo da assinatura não será disponibilizado".

Sobre o que não respondeu, disse que cabe ao produtor interpretar as normas, com competências próprias ou apoio especializado.

**O que mudou por causa disto:**

- **`assinatura/` saiu deste repositório.** Nunca assinou uma fatura real nem teve uma chave verdadeira. Fica um assinante só para os testes, com uma chave que se deita fora. O que já foi publicado continua no histórico, por isso o módulo que assinar faturas reais não pode depender de este ser segredo. O que tem de ser secreto é a chave.
- **`impressao/`, que desenha as faturas, também saiu.** A AT admite que se publique código com o aviso, mas diz que as fontes dos modelos não se distribuem. Não é claro se isso proíbe publicá-las ou só entregá-las com o programa certificado. Daqui em diante, seguimos a leitura mais estrita e não as publicamos. **As que já foram publicadas continuam no histórico do Git.** Se têm de sair também de lá é dúvida para um especialista (2.7).

**2.1. É produtor quem publica as versões e tem a chave, mesmo que outras pessoas tenham escrito parte do código?** O anexo diz que o certificado é emitido em nome de quem tem os direitos de autor do programa. Não diz o que acontece quando são de várias pessoas, e aqui quem contribui continua dono do que escreveu.
Por agora, não se junta código de outras pessoas ao programa até isto estar resolvido.

**2.2. O certificado vale só para as versões publicadas pelo produtor, e como devem ser identificadas?**
**Respondido:** as versões que se descarregam, compiladas ou em código, não estão certificadas, e tem de se dizer isso onde estiverem. O README di-lo. Só prevemos pedir o certificado para a que o produtor aloja. É escolha nossa, tirada destas respostas: a AT não diz que um programa certificado só possa correr no alojamento do produtor.

**2.3. Quem alterar o programa, ou o alojar para os seus clientes, precisa de certificado e chave próprios?** A resposta 37 das perguntas frequentes de 2010 diz que o software livre não está dispensado e que quem presta serviços sobre ele o tem de certificar.
A AT não respondeu diretamente.
Por agora, assumimos que sim.

**2.4. A edição alojada e a instalada pelo cliente precisam de um certificado ou de dois?** **Respondido:** "por cada aplicação informática apenas pode existir um certificado". Não prevemos uma edição instalada pelo cliente (2.2).

**2.5. Um certificado pedido em nome individual pode passar para uma empresa?** **Respondido: não.** A empresa tem de adquirir os direitos de autor, prová-lo e pedir um certificado novo, com nova declaração modelo 24. O anterior só se anula depois. Se a equipa técnica mudar, a AT aconselha a trocar também a chave. Aos dados que já existem "deverá dar cumprimento ao disposto no ponto 2.3 do Despacho n.º 8632/2014 [...], com as devidas adaptações" (6.14).

**2.6. As perguntas frequentes de 2010 sobre certificação continuam válidas?** Só as encontrámos num site que não é da AT. Ela não disse se continuam válidas: respondeu que o produtor deve repudiar as fontes que não sejam fidedignas.
Não servem de fonte.

**2.7. O que conta como "fontes" dos modelos das faturas?** Esta é para um especialista em certificação. A AT diz que os relatórios, incluindo as faturas, "são disponibilizados em versão compilada, não sendo distribuídas as 'fontes'". Não diz se isso é só o desenho da página ou também o código que junta o que ela leva. Nem diz o que fazer às que já foram publicadas, que continuam no histórico do Git.
Por agora, seguimos a leitura estrita no que se publica e uma mais larga no que conta como "fonte". A estrita: a AT podia querer dizer só que as fontes não vão com o programa certificado, e nós também deixámos de as publicar. As antigas ficam no histórico, porque apagá-las de lá não as tirava a quem já as tem. A larga: tomamos por "fonte" só o desenho, que diz onde fica cada coisa, com que letra e com que tamanho. O código que escolhe as palavras e faz as contas fica público, porque é a lei aplicada a cada documento, e sem ele ninguém podia conferir se o programa a cumpre. É uma leitura nossa. Está em `servidor/src/print.rs`, e quem desenha é [outro programa](assinar-e-imprimir.md).

**2.8. Um assinante só para testes é "o módulo da assinatura"?** Também é para um especialista em certificação. A AT diz que "o módulo da assinatura não será disponibilizado". O servidor não se consegue testar sem alguma coisa que assine, por isso fica aqui um programa que o faz.
Por agora, lemos que não é: esse módulo é o que assina documentos com a chave do produtor, e este não tem maneira de a receber. A chave dele nasce quando arranca, nunca é escrita e acaba com ele. **O que protege é o servidor:** recusa as chaves deste programa em qualquer versão com um produtor verdadeiro. É uma leitura nossa. Está em `testes/src/signing.rs`.

## Pedido 3: arredondamento e ordem dos documentos

**3.1. Meio cêntimo arredonda-se para cima?** O Despacho só diz "arredondado a duas casas decimais" (2.6.7).
**Resposta às duas, 3.1 e 3.2:** "Arredondamento padrão". Lemo-lo como meio cêntimo para cima, uma só vez. Está em `motor/src/totals.rs`.

**3.2. Arredonda-se uma só vez ou casa a casa?** Com 10,1446, uma só vez dá 10,14 e casa a casa dá 10,15. As perguntas frequentes de 2010 arredondam casa a casa.
Uma só vez, como se diz na 3.1. Está em `motor/src/totals.rs`.

**3.3. Com várias taxas de IVA, arredonda-se cada taxa ou só o total?**
**Resposta:** "Ambas são admissíveis, no entanto, vide resposta à questão seguinte", que é a 3.4.
Só o total. A base e o IVA de cada grupo do resumo (região, tipo de taxa e percentagem) guardam-se com até dez casas. Está em `motor/src/totals.rs`.

**3.4. Com preços com IVA incluído, onde se acerta o cêntimo que sobra?** Um artigo de 3,51 euros com IVA a 4% tem uma base de 3,375 e um imposto de 0,135. Arredondados, dão 3,38 e 0,14, que somam 3,52. Só acontece quando os dois valores caem em meio cêntimo. O Despacho prevê estes preços (3.2.3), mas não este caso.
**Resposta:** "Em qualquer campos decimal ou monetário com exceção do GrossTotal deve utilizar-se mais do que 2 casas decimais para evitar erros de arredondamento", também com IVA incluído. Assim, 3,375 e 0,135 somam 3,51, e não há cêntimo a acertar.
A base e o IVA têm hoje até dez casas, no documento e no SAF-T, e o total arredonda-se uma só vez. Uma linha isenta e outra não sujeita, de 0,335 cada, dão 0,67. A AT não diz quantas casas: dez é escolha nossa. O PDF e o código QR mostram cada valor ao cêntimo. Os documentos emitidos antes ficam como estavam. Os recibos continuam ao cêntimo: dizem o que se recebeu, e o programa não calcula neles nem base nem IVA. O motor ainda só aceita preços sem IVA.

**3.5. Depois de alguém confirmar um relógio atrasado, o documento pode ficar na mesma série?** O Despacho manda pedir a confirmação (3.4.3), mas também que a numeração siga a data e a hora (3.2.1).
**Resposta:** "Ambas as situações são admissíveis". Fica na mesma série, com confirmação. Está em `motor/src/series.rs`.

**3.6. Com que código sai um alimento com IVA a 0% em 2027?** O Orçamento do Estado para 2027 manda o Governo definir um cabaz de alimentos com uma taxa de 0%, de 1 de janeiro a 31 de março, renovável (Decreto da Assembleia n.º 124/XVII, artigo 106.º). O SAF-T exige um motivo de isenção quando a taxa é zero, e o único parecido, o M26, é da Lei n.º 17/2023, que já não está em vigor.
A 27 de dezembro de 2026, o decreto está promulgado, e o Presidente anunciou que ia pedir ao Tribunal Constitucional que fiscalizasse esta norma. Não encontrámos a lei no Diário da República, nem a lista de alimentos, nem um código novo na tabela da AT.
**Resposta:** "Será oportunamente divulgado no respetivo Manual". Até lá, o motor não tem código para este caso.

**3.7. Que código leva em 2027 a construção civil faturada a quem não deduz IVA?** A partir de 1 de janeiro de 2027, a autoliquidação passa a valer também para esses clientes, com a menção "IVA - Autoliquidação" (Ofício-Circulado n.º 25132/2026, pontos 5, 19 e 30). A tabela de códigos da AT, na versão 4.0, de junho, ainda limita o M31 a clientes com direito à dedução, total ou parcial, e o M35 às obras da verba 2.42.
Por agora, o motor aceita o M31, que é o código do mesmo artigo (2.º, n.º 1, alínea j)). Está em `motor/src/exemption.rs`.

## Pedido 4: horas, falhas e cópias de segurança

**4.1. Como se verifica a ordem dos documentos na hora que se repete em outubro, ou entre lojas de Lisboa e dos Açores?** O Despacho manda comparar a hora do sistema com o `SystemEntryDate` do último documento e pedir confirmação se for anterior (3.4.3). Esse campo tem a hora local, sem fuso (Portaria n.º 302/2016, anexo I, 1 j)). À letra, o programa pediria confirmações sem haver nada de errado no relógio.
**Resposta, sobre a hora que se repete:** "A mudança de hora é um exceção". Lemo-la como aceitando esse caso. Não fala de uma empresa que muda de fuso.
A ordem verifica-se em UTC e o documento leva a hora local. O mesmo acontece quando uma empresa muda de fuso: de Lisboa para os Açores, a hora local do documento seguinte pode ser anterior à do último, na mesma série, e não se pede nada. Está em `motor/src/series.rs`.

**4.2. Numa loja dos Açores, regista-se a hora dos Açores ou a de Lisboa?**
**Resposta:** pode usar-se a hora local, converter a do servidor para a de Portugal continental ou dos Açores, ou dizer o fuso do servidor no `HeaderComment` do SAF-T. A AT aconselha a conversão, porque nos documentos de transporte a hora impressa tem de ser a de Portugal continental ou a dos Açores.
Fica a hora local de quem emite.

**4.3. Se o programa passar para uma segunda base de dados sem perder documentos, as séries podem continuar?** O Despacho manda fechá-las depois de repor uma cópia (2.5.1) e admite bases de dados simultâneas (3.1.2).
**Resposta: sim**, se se provar que nenhum documento se perdeu.
Por agora, fecham-se sempre, porque o programa ainda não faz essa prova. Depois de repor uma cópia, continuam a fechar-se. Vale também para mudar de servidor. Está em `servidor/src/restored.rs`.

**4.4. Quando a integridade falha, pára só a empresa afetada?** Decreto-Lei n.º 28/2019, artigo 11.º, n.º 2, alínea c).
**Resposta: sim**, só a empresa afetada. E junta uma regra: "os programas multiempresa têm de utilizar bases de dados distintas por sujeito passivo utilizador, não sendo admissíveis bases de dados e/ou tabelas partilhadas. Também tem de existir controlo de acessos sempre que pretenda aceder a cada uma dessas empresas, autenticando-se para o efeito."
Cada base de dados só aceita uma empresa (`servidor/migrations/0016_one_company.sql`), e as pessoas e as palavras-passe estão nessa base. Lemos "bases de dados distintas" como bases do Postgres diferentes, que podem estar no mesmo servidor.
A AT não o diz nem o proíbe.
Se o mesmo NIF ficasse em duas bases, podia haver dois documentos com o mesmo número. Por isso, o programa não abre nenhuma das duas, e o comando que cria uma empresa confere primeiro todas as bases da instalação, que são as do mesmo servidor Postgres com o mesmo começo de nome (`servidor/http/src/databases.rs`). Não vê as de outra instalação.
O programa serve várias empresas, cada uma com a sua base, as suas contas e a sua entrada (`servidor/http/src/companies.rs`).
**Duas leituras nossas, que a AT não diz nem nega:**
Lemos "autenticando-se para o efeito" assim: a pessoa entra em cada empresa, com um nome e uma palavra-passe que só servem nela. A AT não diz que as palavras-passe têm de ser diferentes.
Depois de entrar em várias, pode passar de uma para outra sem voltar a escrever a palavra-passe, enquanto a sessão de cada uma durar: até 12 horas, ou 60 minutos sem a usar. Cada pedido confere a sessão da sua empresa. Há uma leitura mais estrita, em que se escreve a palavra-passe de cada vez que se muda de empresa. Fica por confirmar.
Hoje, a empresa pára por inteiro. Não emite nem anula documentos.
Há uma exceção, só em instalações com documentos de antes de a base de dados guardar que chave é cada versão. Se a assinatura de um documento não for de nenhuma das chaves configuradas, e nenhum outro documento provar que a chave dessa versão é a certa, não se sabe se foi o documento que mudou ou se a chave está trocada. Nesse caso, como cada base só tem uma empresa, essa empresa não abre, e as outras trabalham. O programa di-lo nos registos, e diz a quem gere a instalação que tem de confirmar a chave. Se ela for a certa, a empresa deve ser tratada como parada. Está em [base-de-dados.md](base-de-dados.md#uma-chave-trocada-ou-um-documento-alterado).

**4.5. O relato técnico do produtor envia-se à AT ou guarda-se?**
**Resposta:** envia-se, pelo e-Balcão.

**4.6. O disco e as cópias de segurança podem ser cifrados?** O Despacho diz que a base de dados "não pode estar encriptada" (2.1.2).
A AT não respondeu a esta. Por agora, sem escolha: tem de se resolver antes de haver dados reais, porque também está em causa a proteção de dados pessoais.

**4.7. Um relógio atrasado também se confirma ao anular?** O Despacho só o pede "antes da emissão" de um documento (3.4.3). Sem isso, um documento podia ficar anulado antes de ser emitido.
Por agora, sim, e compara-se em UTC, como na 4.1. Na hora que se repete em outubro, o SAF-T pode mostrar uma anulação com uma hora local anterior à da emissão, sem haver nada de errado. Está em `servidor/src/cancel.rs`.

**4.8. Há um prazo para anular um documento?** As perguntas frequentes da AT dizem que se anula um documento "invalidamente emitido", desde que o original não fique com o cliente (2764). O Ofício-Circulado n.º 25131/2026 manda anular as faturas com erros formais ou de vendas que não existiram, mesmo depois de entregue a declaração de IVA (pontos 4 e 5). Não encontrámos um prazo.
Por agora, não há prazo.

**4.9. Se nenhuma cópia de segurança tiver o original de um documento alterado, como volta a empresa a emitir?** O Decreto-Lei n.º 28/2019 só pede o relato técnico (artigo 11.º, n.º 2, alínea c)). O Despacho trata dos documentos que faltam na cópia reposta (2.5.2), mas não de um que está na base de dados com outro conteúdo.

1. Depois do relato, a empresa pode emitir em séries novas, ficando o documento alterado identificado no relato?
2. Se houver o duplicado, em papel ou em PDF, pode integrar-se como no ponto 2.5.2, embora o número original ainda exista na base de dados?
3. No SAF-T, o documento alterado sai como está, sai como anulado ou não sai? E, se o duplicado se integrar noutra série, qual dos dois fica ativo, para a venda não contar duas vezes?

Por agora, a empresa fica parada.

**4.10. Enviado o relato técnico, a empresa pode emitir logo? E, enquanto está parada, como passa faturas?** A lei impede o uso do programa até o produtor "produzir relato técnico" (Decreto-Lei n.º 28/2019, artigo 11.º, n.º 2, alínea c)). A AT disse que o relato se envia (4.5), mas não se é preciso esperar por uma resposta. Fora do programa, encontrámos dois meios, com as fontes lidas a 28 de dezembro de 2026:

- **O Portal das Finanças.** Desde 1 de julho de 2025, quem tem de passar faturas segundo as regras portuguesas pode usar as aplicações da AT (artigo 4.º-A, n.º 1). A lei não fala de um limite de volume de negócios, e o [Ofício-Circulado n.º 25066/2025](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/instrucoes_administrativas/Documents/Oficio_circulado_25066_2025.pdf), parte II, inclui quem é obrigado a usar um programa certificado. Diz também que a abertura às pessoas coletivas é "faseada". Na [página das aplicações](https://info.portaldasfinancas.gov.pt/pt/apoio_contribuinte/Apps/Pages/Apps_AT_.aspx), a AT já fala de "pessoas singulares ou coletivas", e só de faturas, faturas-recibo e recibos.
- **Os impressos de uma tipografia autorizada.** São para os casos de "inoperacionalidade do programa" (artigo 4.º, n.º 4), que a AT diz existir "quando o acesso a este se mostre inviável", como numa avaria ou sem eletricidade ([Ofício-Circulado n.º 30213/2019](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/instrucoes_administrativas/Documents/Oficio_Circulado_30213_2019.pdf), ponto 7). Aqui há acesso, mas o programa recusa emitir porque a lei o manda.

1. Enviado o relato, a empresa pode emitir logo no programa?
2. O Portal serve durante a paragem? E as faturas passadas lá têm de ser recuperadas para o programa, como as dos impressos?
3. Os impressos também servem, ou esta paragem não conta como "inoperacionalidade"?

Lemos que pode emitir logo, porque a lei só pede que o relato exista. Lemos também que os dois meios servem: o artigo 4.º-A não depende de o programa funcionar, e a empresa continua obrigada a faturar.
Por agora, o programa indica os dois a quem tenta emitir, e o comando que reabre uma empresa ainda não aceita relatos.

**4.11. Um documento já comunicado, que depois se integra pelo duplicado numa série de recuperação, conta duas vezes no e-Fatura?** O Despacho manda integrar assim os que não estão na cópia reposta (2.5.2). Não encontrámos o que acontece ao que já tinha sido comunicado.
O programa já sabe integrar faturas, mas ainda não há ecrã nem PDF para isso. Não avisa de que o mês pode já estar comunicado.

**4.12. A série que recupera duplicados é uma por ano da data dos originais? E a hora da gravação pode andar para trás nela?** O Despacho só diz "específica anual" (2.5.2), e manda pôr a data do original (2.5.6), que pode ser anterior à da fatura recuperada antes. Para a hora, só pede uma confirmação (3.4.3).
Por agora, o ano é o da data dos originais: uma fatura de dezembro recuperada em janeiro vai para a série do ano anterior. A data pode andar para trás. A hora não, nem com confirmação, porque nestas séries a data não diz a ordem. É mais do que a lei pede, e quem ficar com o relógio errado pode abrir outra série. Está em `motor/src/series.rs` e em `servidor/src/recover.rs`.

## Pedido 5: credenciais, acessos, modelos de impressão e recibos

**5.1. O programa pode guardar, cifrada, a palavra-passe de um subutilizador que só comunique séries e faturas?** O manual de comunicação de séries diz que as credenciais não devem ficar no programa.
**Resposta, a esta e à 5.2:** "Matéria que não se insere nas competências deste serviço". Por agora, não se guardam credenciais do Portal das Finanças.

**5.2. Se não puder, como comunica as faturas um programa alojado, sem pedir a palavra-passe de cada vez?**

**5.3. Os utilizadores podem entrar sem palavra-passe, com uma passkey ou uma conta externa?** O Despacho só fala de palavras-passe (3.1.1).
A AT não respondeu: disse que cabe ao produtor interpretar. Fica a palavra-passe com mudança no primeiro acesso.

**5.4. O utilizador pode mudar logótipo, cores, tipo de letra e rodapé sem o produtor validar?** O Despacho reserva o desenho dos modelos ao produtor (3.2.9).
**Resposta:** "Consulte o Despacho n.º 8632/2014". Por agora, o utilizador não muda nada.

**5.5. Pode mostrar-se um rascunho ao cliente final no ecrã, com a indicação de que não tem valor fiscal?** O Despacho proíbe imprimi-lo (1.10). O [Decreto-Lei n.º 28/2019](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto_Lei_28_2019.pdf) pede número, data, hora, preço, imposto e a indicação de que não são fatura aos documentos que sirvam para conferir mercadorias ou serviços, seja qual for o suporte em que o cliente os veja (artigo 7.º, n.º 2). Não sabemos se um rascunho mostrado no ecrã passa a ser um deles.
**Resposta:** "Não relevante o suporte (papel ou digital) onde o documento fiscalmente relevante (DFR) é exibido. as regras são as mesmas". Não diz se um rascunho é um DFR, mas lemo-la como um não. Os rascunhos só são vistos por utilizadores do programa.

**5.6. O que vai no campo Q do código QR de um recibo?** O campo é obrigatório e leva quatro caracteres da assinatura, mas os recibos não se assinam (Despacho, 1.1). A AT exige o código QR também nos recibos (pergunta frequente 4119).
**Resposta, de 28 de dezembro de 2026:** "Com a publicação do DL n.º 28/2019, os recibos de qualquer tipo são DFR pelo que se lhes aplicam as mesmas regras de emissão. A assinatura (Hash) deverá ser mantida em base de dados e, quando a estrutura do SAF-T PT for alterada, será exportada para o campo correspondente. Entretanto, deverá constar da impressão e do código QR previsto na Portaria n.º 195/2020." DFR são os documentos fiscalmente relevantes.
O Despacho (1.1) ainda diz que os recibos não se assinam. Seguimos a resposta, que é mais recente e mais estrita.
A resposta não diz que campos se assinam. A Portaria n.º 363/2010 só os define para as tabelas 4.1 a 4.3 do SAF-T (artigos 6.º e 7.º), e os recibos estão na 4.4. Lemos "as mesmas regras" como os mesmos campos: a data (`TransactionDate`), a data e a hora de gravação (`SystemEntryDate`), o número (`PaymentRefNo`), o total (`GrossTotal`), que não desconta a retenção (Portaria n.º 302/2016, anexo I, 4.4.4.15.3), e a assinatura do recibo anterior da mesma série. Está em `servidor/src/receipt.rs`.
O papel do recibo já leva os quatro caracteres e o código QR (`servidor/src/print.rs`). **Por fazer:** exportar a assinatura quando o SAF-T tiver um campo para ela. Falta também saber que frase leva, quando houver certificado: o Despacho pede "Emitido por programa certificado" nos documentos que não se assinam, "nomeadamente os recibos" (2.2.3), e "Processado por programa certificado" nos assinados (2.2.2). Lemos a segunda.

**5.7. Um recibo fora do IVA de caixa pode juntar o IVA ao valor recebido, quando o programa sabe qual ele é?** A Portaria n.º 302/2016 define `CreditAmount` e `NetTotal` como valores sem impostos (4.4.4.14.5 e 4.4.4.15.2), mas só pede a taxa nos recibos que discriminem impostos (4.4.4.14.6). A pergunta frequente 2795 admite recibos que não os discriminam. Mas a 2794 manda pôr o valor recebido, com imposto zero, "nas situações em que não seja possível determinar os impostos". E os dois recibos `RG` do ficheiro de demonstração separam o IVA.
Por agora, o valor é o que se recebeu, com o IVA lá dentro, e o imposto é zero. Os recibos que têm mesmo de separar o IVA, por causa do regime de IVA de caixa, recusam-se (Decreto-Lei n.º 71/2013, anexo, artigo 6.º, n.º 3). O campo L do código QR também existe para "recibos gerais sem discriminação de imposto". Está em `motor/src/saft/mod.rs`.

**5.8. Para o primeiro acesso e para recuperar o acesso, basta dar à pessoa um código que só serve uma vez, em vez de uma palavra-passe provisória?** O Despacho manda "alterar a palavra passe" no primeiro acesso, e diz que o administrador não pode conhecer a nova. Para quem a perdeu, o administrador pode iniciar outra, que "deve ser também alterada, logo que acedida" (3.1.1). Nos dois casos fala de uma palavra-passe que se altera. Com um código, não há nenhuma.
Por agora, sim, nos dois casos. O código tem prazo e só permite escolher a palavra-passe. Quem o gera podia usá-lo antes da pessoa, tal como podia usar uma palavra-passe provisória. Fica registado quem o gerou e quando foi usado, e a pessoa dá por isso, porque o código dela deixa de funcionar. Está em `servidor/migrations/0007_access.sql`.

**5.9. Se a mesma instalação servir várias empresas, quem conta como administrador para repor a palavra-passe de alguém?** (Despacho, 3.1.1) Se for o de cada empresa, o de uma pode ficar com a conta de quem também trabalha noutra.
A pergunta deixou de se pôr: cada empresa tem as suas contas (4.4), e o administrador de uma não chega às das outras, mesmo que a pessoa seja a mesma.

**5.10. Se um programa entrar com as credenciais de um utilizador e emitir por ele, estamos no caso da API?** É parecida com a 1.3.
Por agora, uma credencial de API nunca poderá emitir, mas o programa não consegue distinguir uma pessoa de um programa que tenha a palavra-passe dela. A base de dados só aceita documentos e anulações com a sessão de uma pessoa. Está em `servidor/migrations/0008_people_issue.sql`.

**5.11. Por quanto tempo é preciso guardar quem entrou, e quem tentou entrar?** Não encontrámos um prazo próprio. O de 10 anos é o dos "livros, registos" e documentos de suporte (Decreto-Lei n.º 28/2019, artigo 19.º, n.º 1), que não fala de entradas. Mas a lei também se pode ler ao contrário: os programas têm de garantir a "gestão de acessos" e a informação necessária "à reconstituição e verificação" das operações (artigo 11.º, n.º 2, alínea a)), e essa informação guarda-se durante o mesmo prazo (artigo 19.º, n.º 3, alínea a), iii)). Uma entrada pode fazer parte dela.
Por agora, a escolha é nossa: as tentativas falhadas apagam-se ao fim de 1 dia, e as sessões e os códigos 90 dias depois de acabarem. As mudanças de permissões, e quem emitiu ou anulou, ficam para sempre em `audit_log`. Está em `servidor/migrations/0007_access.sql`.

**5.12. Pode anular-se uma fatura que já tem recibos?** O Despacho só proíbe anular um documento quando há sobre ele uma nota de crédito ou de débito por anular (3.3.8), e não fala de recibos. Visto assim, nada o impede: a fatura foi mal emitida, e o recibo continua a dizer que o dinheiro entrou, que é para isso que serve (pergunta frequente 2793). Mas o recibo identifica a fatura que liquida (Portaria n.º 302/2016, anexo I, 4.4.4.14.2), e ficava a dar por paga uma que já não conta.
Por agora, não. Anulam-se primeiro os recibos, e depois a fatura. Está em `servidor/src/cancel.rs`.

**5.13. Para anular um recibo, também é preciso que o original não tenha ficado com o cliente?** A pergunta frequente 2764 diz que o original de um "documento" anulado "em circunstância alguma pode ficar na posse do cliente". Os exemplos dela são faturas e documentos de conferência ou de transporte, o que deixa pensar que só fala desses. Mas no fim remete também para o campo `PaymentStatus`, que é o estado dos recibos.
**Uma fatura, uma nota ou um recibo que seguiu por email não tem papel para devolver.** A mesma resposta não diz se basta que o cliente apague a mensagem, nem que prova guarda quem anula. O cliente pode também tê-la reenviado, ou tê-la numa cópia de segurança.
Por agora, sim, também nos recibos: quem anula tem de confirmar que o cliente não ficou com o original. Se o recebeu por email, pede-se-lhe que o apague. Não sabemos se chega. Enquanto um envio está por resolver, nada se anula. Está em `servidor/src/cancel.rs` e `servidor/src/receipt.rs`.

**5.14. Pode passar-se um recibo só com o imposto que o cliente reteve, sem nenhum valor recebido?** Serve a quem recebeu o resto noutro recibo e se esqueceu da retenção. A Portaria n.º 302/2016 não marca a forma de pagamento como obrigatória (anexo I, 4.4.4.10), embora mande preencher os campos assim quando há informação. O esquema do SAF-T também a deixa faltar, e o total do recibo não desconta a retenção (4.4.4.15.3). Mas a pergunta frequente 2793 diz que os recibos são emitidos "pelas importâncias embolsadas", e aqui não se embolsa nada.
Por agora, sim. A outra saída é anular o primeiro recibo e passar outro com tudo. Está em `servidor/src/receipt.rs`.

**5.15. Por quanto tempo se pode mostrar o nome de quem já saiu da empresa?** Esta não é para a AT, mas para quem souber de proteção de dados. O Despacho proíbe voltar a usar o código de um utilizador que já tenha feito movimentos fiscalmente relevantes (3.3.6), o que obriga a guardar o código, mas não fala do nome. O [RGPD](https://eur-lex.europa.eu/legal-content/PT/TXT/?uri=CELEX:32016R0679) limita os dados ao necessário, e só durante o tempo necessário (artigo 5.º, n.º 1, alíneas c) e e)). A pessoa pode pedir que se apaguem quando deixam de o ser (artigo 17.º, n.º 1, alínea a)), a não ser que uma lei obrigue a tratá-los (n.º 3, alínea b)). Os registos da faturação guardam-se 10 anos, com o que for preciso para reconstituir as operações (Decreto-Lei n.º 28/2019, artigo 19.º, n.º 1 e n.º 3, alínea a), iii)). Saber quem está por trás do código de quem emitiu pode fazer parte disso. O nome de quem nunca emitiu nada parece não ter essa razão.
Por agora, o nome fica guardado sem prazo. Veem-no os administradores da empresa e, com `open-fatura list-companies`, quem gere a instalação. Ainda não há código para o apagar. O registo das ações (`audit_log`) e os documentos só têm o código. A escolha que nos parece melhor é apagar o nome 10 anos depois do último documento da pessoa, e logo que ela saia se nunca emitiu. Está em `servidor/migrations/0015_people.sql`.

**5.16. Se um recibo tiver várias faturas e o cliente tiver pago de mais do que uma maneira, o que diz cada fatura no SAF-T?** A pergunta frequente 2783 manda gerar a estrutura `Payment` da fatura "sempre e apenas quando existir informação no repositório de dados", também com o pagamento registado depois, no mesmo programa. O recibo guarda quanto se recebeu de cada fatura, e quanto chegou por cada meio, mas não que dinheiro foi de cada uma. A 3519, sobre seguros, fala de `Payment` "ou" recibo, e no ficheiro de demonstração as faturas pagas por recibo não têm `Payment`. A 2783 é mais direta, e seguimo-la.
Por agora, a fatura só leva o que se sabe: tudo o que entrou, se o recibo for só dela, ou a parte dela, se tiver sido tudo pago da mesma maneira e no mesmo dia. Lemos que o que o cliente reteve não conta: a 2783 fala da "receção de um meio de pagamento", e isso não se recebeu. Nos outros casos não leva nada, e o recibo diz tudo na tabela 4.4. Quando só muda o meio, também se sabem o valor e o dia de cada fatura, e o meio é opcional (4.1.4.20.6.1). Mas a nota do 4.1.4.20.6 pede os montantes por meio, e não sabemos se um pagamento sem ele serve. Está em `servidor/src/saft.rs`.

**5.17. Uma fatura que saiu sem retenção leva no SAF-T a que o cliente fez ao pagar?** Os campos que se sabem preenchem-se (Portaria n.º 302/2016, anexo I, 1, alínea d)), e o 4.1.4.21.3 pede o "montante retido de imposto". Mas o campo P do código QR é o "campo WithholdingTaxAmount do SAF-T", e o código da fatura já saiu impresso sem ele: os dois diziam coisas diferentes do mesmo documento. A pergunta frequente 2784 fala da retenção que deva "constar numa fatura". No ficheiro de demonstração, uma fatura diz 150,00 e o recibo dela diz 135,00, por isso um não vem do outro.
Por agora, não: a retenção vai só no recibo, e a fatura diz o que saiu nela. Está em `servidor/src/saft.rs`.

**5.18. Que taxa se retém na renda de um imóvel recebida numa atividade?** O artigo 101.º, n.º 9, do Código do IRS sujeita os rendimentos prediais de uma atividade a retenção "nos termos do n.º 1". Mas a alínea e) do n.º 1, de 25%, só fala dos rendimentos da categoria F, e estes são da categoria B.
Por agora, a lista propõe essa alínea e o n.º 9, com 25%. A pessoa pode escrever outra lei, e o programa nunca calcula a retenção. Está em `servidor/contract/src/types.rs`.

**5.19. Retém-se IRC nos serviços que uma sociedade presta?** O Código do IRC sujeita-os a retenção (artigo 94.º, n.º 1, alínea g)) e dispensa-a quando são obtidos por entidades "sujeitas, relativamente aos mesmos, a IRC, embora dele isentas" ([artigo 97.º](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/CIRC_2R/Pages/irc97.aspx), n.º 1, alínea d)). Lida à letra, a dispensa podia ser só das entidades isentas.
Por agora, lemos que é de todas as que estão sujeitas a IRC. A lista não propõe nenhuma lei para estes serviços, e o ecrã explica porquê. Está em `servidor/contract/src/types.rs`.

**5.20. Os 25 euros abaixo dos quais não se retém contam por fatura, por recibo ou por pagamento?** A lei fala de cada retenção (Código do IRS, artigo 101.º-B, n.º 1, alínea d), e Código do IRC, artigo 97.º, n.º 1, alínea j)). Um pagamento pode ser de várias faturas, e um recibo de vários pagamentos.
Por agora, o ecrã explica a regra, e quem passa o recibo escreve o que o cliente reteve. O programa não confere este limite.

**5.21. Uma sociedade tem de passar recibo do que recebe, se ninguém o pedir?** Quem trabalha por conta própria tem, de todas as importâncias recebidas (Código do IRS, artigo 115.º, n.º 1). Para uma sociedade só encontrámos o direito de quem paga a exigir quitação (Código Civil, artigo 787.º).

Por agora, os ecrãs dizem que uma sociedade só tem de passar recibo se o cliente o pedir, ou se estiver em IVA de caixa (Decreto-Lei n.º 71/2013, anexo, artigo 6.º). O resto é leitura nossa. Uma fatura-recibo já dá quitação, e não precisa de outro documento.

**5.22. O IVA que um cliente retivesse ia em que campo do SAF-T?** O tipo de imposto retido só aceita "IRS", "IRC" e "IS" (Portaria n.º 302/2016, anexo I, 4.4.4.16.1), e o esquema oficial recusa outro. O tipo pode faltar, mas o campo pede "o tipo de imposto retido". Não encontrámos nenhuma regra que mande um cliente reter IVA. Procurámos em todo o Código do IVA, e não nos outros diplomas, e só há casos em que é o cliente a liquidá-lo, como os do artigo 2.º, n.º 1, do [Código do IVA](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/civa_rep/Pages/iva2.aspx). Aí a fatura já sai sem IVA.
Por agora, é leitura nossa que não há campo para ele: o programa só aceita os três tipos, e não deixa registar IVA retido. Está em `servidor/src/receipt.rs`.

**5.23. Uma fatura já paga saiu com o cliente errado, e ele ficou com o original dela e do recibo. Como se corrige o recibo?** O Ofício-Circulado n.º 25131/2026 aceita uma nota de crédito e uma fatura nova (pontos 65 e 66), mas não fala do que já foi pago. O recibo identifica o cliente e a fatura, e ficam os dois errados.
1. Podemos anular o recibo, embora o original fique com o cliente ([pergunta frequente 2764](https://info.portaldasfinancas.gov.pt/pt/apoio_contribuinte/questoes_frequentes/Pages/faqs-00082.aspx))?
2. Se não, podemos desfazê-lo com um recibo de sinal contrário (2792) e passar outro sobre a fatura nova, com a data de hoje e o dia do pagamento?

A 2764 diz que o original de um documento anulado não pode ficar com o cliente, e remete para o `PaymentStatus`. Por isso lemos que abrange os recibos, como na 5.13. A 2792 só diz como se exporta um documento de sinal contrário, num programa que não anula recibos: não diz se os outros o podem usar. A 2793 diz que os recibos são "pelas importâncias embolsadas", o que pesa contra.
Por agora, uma fatura com recibos não pode ter outra no lugar dela. Está em `servidor/src/replace.rs`.

**5.24. Uma fatura-recibo pode ser só de uma parte do total?** As perguntas frequentes [5813, 5855 e 5856](https://info.portaldasfinancas.gov.pt/pt/apoio_contribuinte/questoes_frequentes/pages/faqs-00288.aspx) falam de quem recebe no dia em que vende, e não dizem se tem de ser tudo. Não encontrámos regra a favor nem contra.
Por agora, tem de ser tudo: o que entrou e o que o cliente reteve dão o total. Quem só recebeu uma parte passa uma fatura e, do que recebeu, um recibo. Está em `servidor/src/paid.rs`.

**5.25. Que dias contam para se poder passar uma fatura-recibo?** As mesmas respostas comparam o dia da venda com o do recebimento: se não coincidirem, "deve ser emitida fatura" e, ao receber, "o respetivo documento de quitação". A 5856 admite-a também nos adiantamentos. São para quem tem atividade em nome individual. O [Ofício-Circulado n.º 25049/2024](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/instrucoes_administrativas/Documents/Oficio_circulado_25049_2024.pdf), ponto 11, alínea c), que é só sobre o ato isolado, compara o pagamento com a emissão. Para as sociedades não encontrámos nada. E nenhuma diz que datas leva a que substitui outra, anulada dias antes por um erro no NIF.
Por agora, a venda e o pagamento têm de ser do mesmo dia, para todos. Exigi-lo a todos, também às sociedades, é leitura nossa, a mais estrita. Se o documento for de um dia posterior, o programa avisa e ficam as datas verdadeiras. Está em `servidor/src/paid.rs`.

**5.26. O que se faz a uma fatura-recibo se o cheque com que foi paga for devolvido?** Quando saiu, o dinheiro parecia ter chegado. A [pergunta 2764](https://info.portaldasfinancas.gov.pt/pt/apoio_contribuinte/questoes_frequentes/Pages/faqs-00082.aspx) e o Ofício-Circulado n.º 25131/2026 tratam dos documentos errados, e este estava certo quando se emitiu. Não encontrámos nada sobre este caso.
Por agora, anula-se se o original voltar, ou credita-se, e passa-se uma fatura. Uma fatura-recibo emitida por engano, sem se ter recebido nada, trata-se da mesma maneira, mas isso não é dúvida: é um documento errado.

**5.27. Com retenção, o `PaymentAmount` de uma fatura-recibo é só o que se recebeu?** A Portaria n.º 302/2016 (anexo I, 4.1.4.20.6.2) pede o "montante por meio de pagamento", e o que o cliente reteve não chegou por meio nenhum. Mas então os pagamentos não somam o `GrossTotal`.
O [ficheiro de demonstração](https://info.portaldasfinancas.gov.pt/apps/saft-pt01/local/saft_idemo599999999.xml) da AT faz assim num recibo, o `PGT 1T1/2`: `GrossTotal` de 1100,00, `WithholdingTaxAmount` de 135,00 e um `PaymentAmount` de 965,00. As faturas-recibo dele que dizem como se pagaram, a `1TR R/1` e a `1TR R/2`, não têm retenção, e nelas os pagamentos somam o total.
Por agora, sim: vai o que se recebeu, e o que se reteve vai em `WithholdingTax`. Está em `servidor/src/saft.rs`.

**5.28. O mesmo pagamento pode estar em duas faturas-recibo, a que se creditou e a que se emitiu em vez dela?** O campo é a "data do pagamento" (4.1.4.20.6.3), e o pagamento foi um só.
Por agora, sim: as duas levam o dia verdadeiro. O programa avisa que já há outra com o mesmo dinheiro, e pede para confirmar. Está em `servidor/src/paid.rs`.

**5.29. Numa venda de 5000 euros, podem receber-se 1000 em numerário e o resto por transferência?** A [Lei Geral Tributária, artigo 63.º-E](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/codigos_tributarios/lgt/Pages/lgt63e.aspx), n.º 1, proíbe o numerário "em transações de qualquer natureza que envolvam montantes iguais ou superiores a (euro) 3 000". O n.º 4 soma "todos os pagamentos associados à venda", mesmo que cada um não chegue ao limite. Nenhum diz se contam os pagamentos feitos de outra maneira.
Por agora, conta a venda toda: a fatura com as notas dela, também com o que o cliente reteve. É leitura nossa, a mais estrita. Se for de 3000 euros ou mais e uma parte for em numerário, o programa avisa e pede para confirmar. Nunca recusa, porque o limite de um particular não residente é de 10 000 euros (n.º 3), há exceções (n.º 6), e um recibo tem de dizer o que se recebeu. Está em `servidor/src/paid.rs`.

## Pedido 6: modo de formação e ficheiros da AT

**6.1. O programa pode ser aberto ao público antes da certificação, só em modo de formação?** (Despacho, 1.5)
**Resposta: não.** Os documentos de formação são emitidos "em ambiente de produção do programa de faturação num módulo especificamente desenvolvido com o intuito de formar os utilizadores", e os programas em produção "têm de se encontrar previamente certificados".
Não se abre ao público antes da certificação. Nenhuma versão foi publicada. O código continua à vista, com o aviso de que não está certificado (2.2), e quem o corre para o desenvolver usa dados inventados.

**6.2. É obrigatório comunicar as séries de formação, mesmo antes de haver certificado? Os seus documentos levam ATCUD e QR e entram no SAF-T?** O manual de comunicação de séries prevê o tipo F, de formação (Aspetos Específicos, 1.3.6), e aceita um pedido sem número de certificado.
A lei diz que o código que vai no ATCUD é atribuído pela AT quando se comunica a série (Decreto-Lei n.º 28/2019, artigo 35.º, n.º 2; Portaria n.º 195/2020, artigo 3.º, n.º 1). Segundo as perguntas frequentes da AT, uma série de formação "deve ser comunicada, indicando que se trata de uma série de formação" ([pergunta 4328](https://info.portaldasfinancas.gov.pt/pt/apoio_contribuinte/questoes_frequentes/pages/faqs-00594.aspx), aberta a 30 de dezembro de 2026). Não distinguem um programa com certificado de um que ainda não o tem, e não encontrámos nada que o faça, nem que permita usar outro código.
Quando lho perguntámos, a AT não respondeu a esta parte, nem à 6.3 e à 6.6: disse que a formação é um módulo de um programa já certificado.
**Antes do certificado, não se comunica nenhuma,** porque as empresas são inventadas e não há quem a comunique. Quem desenvolve cria séries sem o código da AT, e o programa põe um que começa por `FORMACAO`, para ninguém o tomar por um da AT. Depois do certificado, prevemos comunicá-las com o tipo F e tratar os documentos como os outros. Esta escolha é nossa. O ficheiro SAF-T deles leva no cabeçalho os dados de quem produz o programa, como os próprios documentos (Despacho, 1.5), embora a AT diga que esses campos são do sujeito passivo (pergunta frequente 2745).

**6.3. Que dados de quem produz o programa vão no cabeçalho, se for uma pessoa e não uma empresa?**
Por agora, só está escolhido de onde vêm: entram na versão que o produtor compila para o seu alojamento, que não se publica. Não estão na configuração, para ninguém os trocar, nem no código, para uma versão modificada não sair com a nossa identidade. Uma versão sem eles não emite.

**6.4. Faturas antigas importadas só para consulta têm de voltar a sair no SAF-T?** (Despacho, 2.6.6)
**Resposta: sim.** O programa ainda não importa faturas. Quando o fizer, tem de as exportar.

**6.5. O esquema, o ficheiro de demonstração e as chaves de exemplo da AT podem estar neste repositório?**
**Resposta:** pode usar-se uma hiperligação para o Portal das Finanças. Não estão, nem vão estar: `scripts/fetch-official-files.sh` descarrega os que os testes usam e confere-os por hash.

**6.6. Um documento de formação emitido antes do certificado leva a assinatura no SAF-T?** A Portaria n.º 302/2016 manda pôr `0` nos campos `Hash` e `HashControl`, mas não pela mesma razão (anexo I, 4.1.4.4 e 4.1.4.5). No `Hash`, é "caso não haja obrigatoriedade de certificação". Só no `HashControl` é "caso o documento seja gerado por um programa não certificado". E não diz o que fazer a esses documentos num ficheiro exportado depois da certificação.
E podem imprimir-se outra vez, depois de haver certificado? Para quem junta documentos feitos noutro programa, o Despacho n.º 8632/2014 proíbe reimprimir os de um não certificado, e manda escrever `HashControl` com a menção "Não certificado" (2.3.4, alínea f)). Este seria o mesmo programa, e o Despacho não trata desse caso. Essa menção também não cabe no ficheiro: o esquema oficial só aceita em `HashControl` números, ou um número seguido da identificação de um documento recuperado.
O número do certificado no cabeçalho do SAF-T, "se não aplicável, deve ser preenchido com 0" (1.15). Lemos que vale para um programa que ainda não o tem, e o campo R do código QR segue-o.
Por agora, sem certificado vai sempre `0`, e com certificado todos os documentos têm de estar assinados. Está em `motor/src/saft/mod.rs`. Uma versão com certificado começa por recusar as séries de antes, também para imprimir. Está em `servidor/src/mode.rs`.

**6.7. O ficheiro de faturação de um só mês leva `F` ou `P` no campo do sistema contabilístico?** A Portaria n.º 302/2016 pede `P` nos ficheiros mensais das aplicações integradas, e diz que os das aplicações só de faturação têm "todas as tabelas anteriores" (anexo I, 1, alínea i)). Não é claro se isso inclui o `P`.
Por agora, vai `F`. Está em `motor/src/saft/mod.rs`.

**6.8. Um cliente com NIF que mudou de morada tem um registo ou dois, e com que dados?** Só pode haver um registo por `CustomerID` (anexo I, 2.2.1). Para quem não deu o NIF, a AT pede um por cada identificação, "por exemplo nome ou morada" (pergunta frequente 2753). Não diz o que fazer quando há NIF.
A Portaria n.º 302/2016 quer na tabela os registos "movimentados no período" do "ficheiro de clientes", e os que só estão nos documentos (anexo I, 2.2). A pergunta frequente 2747 repete-o: "respetivas fichas acrescidas dos dados provenientes" da "documentação emitida". Lidas à letra, a base é a ficha, e os documentos juntam o que lhe falta. Nenhuma diz qual vale quando a ficha e a fatura não dizem o mesmo, nem se a ficha é a de hoje ou a do período.
1. Se a ficha mudou depois da última fatura, o ficheiro leva a morada da ficha ou a da fatura?
2. Se for a da ficha, o ficheiro de um período antigo muda quando ela muda?

Por agora, tem um, com os dados da fatura mais recente que conta, entre as do período, as que as notas dele corrigem e as que os recibos dele liquidam. As fichas não entram, nem as dos artigos. Assim, o ficheiro de um período não muda porque alguém corrigiu uma ficha, e diz o mesmo que as faturas, que no SAF-T só levam o `CustomerID`. Está em `servidor/src/saft.rs`.

**6.9. Um documento de formação de um programa sem certificado leva impressos os quatro caracteres da assinatura?** A Portaria n.º 363/2010 pede-os nos "documentos assinados", com o número do certificado (artigo 6.º, n.º 3), e o Despacho junta-os a "Processado por programa certificado" (2.2.2). Um programa sem certificado não pode escrever essa frase.
Por agora, vão só os quatro caracteres, sem mais nada. Está em `servidor/src/print.rs`.

**6.10. Os 30 x 30 milímetros do código QR incluem a margem de segurança?** As especificações técnicas pedem um mínimo de 30 x 30 mm e uma margem de 0,25 cm (secção 2), e não dizem se uma conta com a outra.
Por agora, não incluem: o código tem pelo menos 30 mm sem a margem. Está no programa que desenha as faturas, que não está neste repositório (pedido 2).

**6.11. Voltar a enviar o mesmo PDF por email é uma 2.ª via?** O Despacho manda dizer que uma 2.ª via não é o original (2.2.15), mas não diz o que ela é quando o documento é um ficheiro.
Por agora, só o primeiro PDF que o programa faz é o original. Todos os outros dizem que são 2.ª via. Reenviar o ficheiro que se guardou da primeira vez não passa pelo programa. Está em `servidor/src/print.rs`.

**6.12. Descarregar outra vez o PDF de uma fatura dá uma 2.ª via?** O Despacho manda que uma 2.ª via indique que não é um original (2.2.15). Esse ponto fala de "impressão" e de "reimpressão", e não diz se descarregar outra vez o mesmo ficheiro é uma delas.
Por agora, sim, e é escolha nossa: só o primeiro PDF é o original, e o pedido responde qual deles é. Está em `servidor/contract/src/types.rs`, em `PrintedDocument`.

**6.13. Como se calcula o dígito de controlo de um NIF, e há NIF válidos que falhem a conta?** O [Decreto-Lei n.º 14/2013](https://files.diariodarepublica.pt/1s/2013/01/01900/0054200548.pdf), lido a 27 de dezembro de 2026, só diz que o último dígito é de controlo nos NIF das pessoas singulares (artigo 4.º, n.º 1). Aos que a AT atribui a outras entidades, começados por 7, aplica a mesma regra "com as necessárias adaptações" (artigo 11.º, n.º 3). O das empresas é o NIPC, atribuído pelo Registo Nacional de Pessoas Coletivas (artigo 11.º, n.º 1), e essa regra não a lemos. A AT recusa numa das suas declarações os NIF que não respeitem o "algoritmo de validação do check-digit" ([manual da DMIS](https://info.portaldasfinancas.gov.pt/pt/apoio_ao_contribuinte/Outras_entidades/Suporte_tecnologico/Webservice/DMIS/Documents/Entrega_da_declaracao_DMIS.pdf), erro 1002). Não encontrámos nenhum texto oficial com a conta, nem a dizer se há exceções.
Por agora, usamos a conta conhecida, de módulo 11, para todos, e só para avisar quem escreve o NIF de um cliente de Portugal. Nada é recusado por causa dela. Está em `motor/src/nif.rs`.

**6.14. Se o programa passar a ser produzido por outra entidade, as séries que já existem podem continuar?** O Despacho manda que o código de uma série seja "específico de cada um dos estabelecimentos e ou programa(s)" (1.8), e a chave que assina é "de conhecimento exclusivo do produtor do programa" (Portaria n.º 363/2010, artigo 3.º, alínea b)). Visto assim, outro produtor é outro programa, com outra chave, e tem de abrir séries novas. Mas também se pode ler que o programa é o mesmo e só mudou quem o produz: o Despacho prevê que a chave mude, e manda gravar em cada documento a versão da que o assinou (2.1.3 e 2.1.4). Não diz se isso pode acontecer no meio de uma série.
**Resposta, num anexo ao pedido 2:** com um certificado novo, aos dados que já existem "deverá dar cumprimento ao disposto no ponto 2.3 do Despacho n.º 8632/2014 [...], com as devidas adaptações". Esse ponto trata de documentos vindos de outros programas, e proíbe juntar origens diferentes na mesma série (2.3.3). Lemo-lo assim: os documentos antigos ficam nas séries deles, e o novo produtor abre séries novas.
**Por fazer:** hoje, as séries continuam, e os registos avisam. Todos os documentos são ainda de formação. Cada série já guarda o número de certificado de quem a criou, e um programa com outro número não emite nela. Hoje isso não separa dois produtores, porque nenhum tem número e ficam ambos com `0`. O SAF-T leva no cabeçalho só o produtor da versão que o exporta. Está em `servidor/http/src/producer.rs`.

**6.15. O portal da AT recusa um ficheiro SAF-T de formação, se alguém o entregar por engano?** O ficheiro leva no cabeçalho o NIF de quem produz o programa, e não o da empresa, e `0` no número do certificado (6.2 e 6.6). Antes do certificado, não se comunica nenhuma série (6.2), por isso não há nada na AT com que o comparar. Não encontrámos nenhum texto que diga o que o e-Fatura faz a um ficheiro assim, nem um campo do SAF-T feito para o dizer.
Por agora, não contamos com isso. O ecrã avisa antes de descarregar, e o nome do ficheiro começa por `TESTE`. O mesmo aviso vai dentro do ficheiro, nos comentários do cabeçalho (`HeaderComment`; Portaria n.º 302/2016, anexo I, 1.18), que é um campo livre com 255 caracteres. Este último perde-se se o programa do contabilista importar só os documentos: cada fatura tem lá um número igual aos outros e o estado `N`, de normal. Está em `servidor/http/src/exports.rs` e em `servidor/src/saft.rs`.

**6.16. Que nome leva no SAF-T um cliente que só deu o NIF, numa fatura que não é simplificada?** `CompanyName` é obrigatório (Portaria n.º 302/2016, anexo I, 2.2.4). A pergunta frequente 2755 trata de uma ficha só com o NIF e manda preencher estes campos "com uma expressão que indicie a sua inexistência, por ex. 'Omisso'". Mas fala de fichas "para o qual foram emitidas exclusivamente faturas simplificadas". Numa fatura, o nome também só é obrigatório se o cliente for sujeito passivo (Código do IVA, artigo 36.º, n.º 5, alínea a)).
Por agora, usamos "Omisso" também nas faturas, porque o campo e a falta são os mesmos. A morada vai com "Desconhecido", como nas outras fichas em que ninguém a escreveu. No papel fica só o NIF. Está em `servidor/src/records.rs`.

**6.17. Sem a norma anual do Orçamento, uma fatura em PDF, sem assinatura e enviada por email, pode arquivar-se só em ficheiro?** Hoje, os PDF servem: todos os anos, o Orçamento manda tratá-los como faturas eletrónicas. O de 2026 fá-lo até ao último dia do ano (Lei n.º 73-A/2025, artigo 95.º, n.º 3), e o de 2027 junta-lhe mais um (Decreto da Assembleia n.º 124/XVII, artigo 122.º, n.º 3), mas a 30 de dezembro de 2026 ainda não o encontrámos no Diário da República. O arquivo só em formato eletrónico é o das faturas emitidas e recebidas por essa via ([Decreto-Lei n.º 28/2019](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto_Lei_28_2019.pdf), artigo 28.º, n.º 1). Sem a norma, a lei indica para elas uma assinatura ou um selo qualificado, ou a troca automática de dados entre os programas das duas empresas, com um acordo próprio (EDI, artigo 12.º, n.º 2). A lista não é fechada, mas a uma empresa que propôs só controlos internos a AT disse que não ([informação vinculativa 17741](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/informacoes_vinculativas/despesa/civa/Documents/INFORMACAO_17741.pdf), pontos 31 e 32).
Quem compra não perde a dedução: a AT aceita para isso o PDF de um programa de faturação, e a razão que dá está no Código do IVA, e não no Orçamento ([ofício n.º 25043](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/instrucoes_administrativas/Documents/Oficio_Circulado_25043_2024.pdf), de 2024). É a nossa leitura.
Por agora, os PDF saem sem assinatura. O formato, PDF/A-2a, deixa que se junte uma mais tarde.

**6.18. Quando o programa envia uma fatura em PDF por email, basta-lhe guardar que o servidor de email aceitou a mensagem?** Entre o que o [Decreto-Lei n.º 28/2019](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/diplomas_legislativos/Documents/Decreto_Lei_28_2019.pdf) exige a um programa de faturação eletrónica está que ninguém possa negar que enviou nem que recebeu (artigo 13.º, alínea b)). Pelo correio eletrónico normal, só se fica a saber que um servidor tomou conta da mensagem ([RFC 5321](https://www.rfc-editor.org/rfc/rfc5321.html), 6.1), e não que ela chegou ao cliente.
Numa nota de crédito, isso não basta, e a AT já respondeu. Para recuperar o IVA, é preciso ter prova de que o cliente soube dela, ou de que o imposto lhe foi devolvido (Código do IVA, artigo 78.º, n.º 5). O [Ofício-Circulado n.º 25131/2026](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/instrucoes_administrativas/Documents/Oficio-circulado-25131-2026.pdf), de 21 de dezembro, dá este caso como exemplo: chega que o destinatário do email responda "Confirmamos a receção da nota de crédito n.º X" (exemplo 2). Também serve o registo de quem a abriu num portal com entrada própria (exemplo 3), ou o comprovativo do reembolso, se disser de que nota é (ponto 12 e exemplo 4). O silêncio do cliente não serve, mesmo que um contrato diga que sim (ponto 14). Em abril, a uma empresa que perguntou, a AT tinha pedido também que o cliente aceitasse cada nota ([informação vinculativa 29882](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/informacoes_vinculativas/despesa/civa/Documents/PIV_29882.pdf), ponto 34). O ofício não o pede, é mais recente e vale para todos, por isso seguimo-lo.
Por agora, o programa não envia documentos.

**6.19. Em 2027, quem muda de programa a meio do ano pode mudar a via por que comunica as faturas?** O Orçamento do Estado para 2027 diz "não sendo possível alterar a via da comunicação no decurso do ano civil" (Decreto da Assembleia n.º 124/XVII, artigo 123.º). Está promulgado, e a 30 de dezembro de 2026 não o encontrámos no Diário da República.
Um caso, para responder com sim ou não: uma empresa comunica por webservice com um programa, e em junho troca-o por outro, que só faz o ficheiro. Pode passar a entregar o ficheiro?
A lei já teve uma regra destas, e em 2015 a AT dava duas respostas, na [mesma página do Arquivo.pt](https://arquivo.pt/wayback/20150416150442/https://info.portaldasfinancas.gov.pt/pt/faturas/faqs_agentes.html), aberta a 30 de dezembro de 2026. A pergunta 2 não abria exceções: a via "deverá ser mantida ao longo de todo o ano civil, não se devendo proceder a alteração para outra modalidade". A pergunta 27 abria uma: a via não mudava dentro do mesmo programa, nem com outra série, mas podia mudar para séries de outro programa. O exemplo era quem deixava o livro de papel e passava a usar um programa. É um precedente, e não uma resposta: não sabemos se a AT o mantém.
Por agora, o programa ainda não faz faturas verdadeiras. O que o ecrã vai dizer está no [contrato](contrato.md#exportar-o-saf-t).

## Pedido 7: notas de crédito e de débito

**7.1. O que se faz ao cêntimo que sobra, ou que falta, quando se credita uma fatura às partes?** Três unidades a 10,01 euros, com IVA a 23%, dão um total de 36,94. Uma nota por cada unidade daria três vezes 12,31, que são 36,93. O Despacho manda controlar as notas parciais "face às quantidades e valores" da fatura (3.2.7), mas não fala do arredondamento.
A [3.4](#pedido-3-arredondamento-e-ordem-dos-documentos) manda usar mais do que duas casas em todos os valores, menos no total com IVA (`GrossTotal`). Mas esse vai ao cêntimo em cada nota, e a resposta não fala de notas parciais.
Nos recibos parciais do IVA de caixa, a AT deixa acertar a diferença no último, com um IVA um cêntimo ao lado da conta (pergunta frequente 2797). Lá, no fim, as somas acabam iguais. **Usar o mesmo nas notas de crédito é leitura nossa**, e deixar a soma das bases diferente também: nenhuma fonte o diz.
**As perguntas:**
1. Em notas de crédito parciais, a soma dos `GrossTotal` arredondados pode não dar o da fatura. Podemos acertar a base de uma nota, sem mexer no IVA, mesmo que a soma das bases passe a da fatura, ou lhe falte (Despacho n.º 8632/2014, 3.2.7), quase sempre até um cêntimo? No pior caso que provocámos, uma só nota ficou a 1,93 euros das suas linhas, e a soma das bases 1,92 euros abaixo da fatura. Era uma fatura de 35,69 euros sem IVA, com 499 notas que só corrigiam a taxa e 52 notas anuladas.
2. Se o IVA que falta não couber no total que resta, pode a última nota levar só o que couber? O pior que provocámos foram 8 cêntimos.

**No SAF-T**, o `NetTotal` de uma nota acertada deixa de ser a soma das suas linhas. Em três unidades a 10,01 euros, a nota da primeira sai com uma linha de 10,01, `NetTotal` 10,0127, `TaxPayable` 2,3023 e `GrossTotal` 12,32. No segundo caso, se restarem 0,01 euros de total e 0,0285 de IVA, a nota sai com base 0,00, IVA 0,0149999999 e total 0,01, e já nenhuma nota leva os 0,0135 de IVA que faltam.

Por agora, fazemos as duas coisas, e a segunda também é leitura nossa. Com tudo devolvido, a soma dos totais dá a da fatura. A base de cada nota mexe-se o mínimo para isso, primeiro nas taxas que ainda têm unidades por devolver. O preço e as quantidades ficam os da fatura, e o PDF explica o acerto quando se vê. O programa avisa quem escreve a nota se a base se afastar dois cêntimos ou mais das linhas, ou se o IVA não couber, e não o impede. Está em `motor/src/totals.rs`.
**A soma das bases é que pode não dar a da fatura, e pode passá-la.** É o que mais pode chocar com a 3.2.7, embora o total nunca a passe. Às vezes não há outra saída: uma linha isenta e outra não sujeita, de 0,335 cada, dão 0,67, e uma nota para cada uma arredondava a 0,34. Medimo-lo a 29 de dezembro de 2026 com 45 mil faturas inventadas por caso. Diz em quantas a base de alguma taxa acaba diferente, com tudo creditado:

| Como se credita | 1 taxa | 2 taxas | 3 taxas | Maior diferença |
|---|---|---|---|---|
| Numa só nota | 0 | 0 | 0 | 0 |
| Em duas notas | 0 | 0,9% | 0,8% | 0,48 cêntimos |
| Em três notas | 0 | 2,5% | 3,3% | 0,48 cêntimos |
| Ao acaso, com 35% das notas anuladas | 4,4% | 9,3% | 12,1% | 1,28 cêntimos |

Nestas 540 mil faturas, com preços de 1 cêntimo a 200 euros, o IVA coube sempre.

Procurámos também os piores casos de propósito, em faturas de até quatro linhas com 60 unidades cada. São os maiores que encontrámos, e não um limite demonstrado: dependem de quantas notas se emitem e anulam.

| O que se fez à mesma fatura | Quanto a base de uma nota se afastou do valor das suas linhas | O IVA que nenhuma nota levou |
|---|---|---|
| Devolver as unidades uma a uma e anular notas, centenas de vezes | 0,93 euros, numa fatura de 1224,20 sem IVA com 521 notas anuladas | 8 cêntimos, numa fatura de 1,40 euros com artigos de 0,2 a 1,4 cêntimos. Se todos custarem 1 cêntimo ou mais, não encontrámos nenhum |
| O mesmo, com descontos | 0,88 euros, numa fatura de 140,99 sem IVA com 474 notas anuladas | Menos de 0,1 cêntimos |
| Emitir muitas notas que só corrigem a taxa das mesmas linhas | 1,93 euros, numa fatura de 35,69 sem IVA com 499 dessas notas e 52 notas anuladas | 8 cêntimos, numa fatura de 0,48 euros com 149 dessas notas. Se todos os artigos custarem 1 euro ou mais, não encontrámos nenhum |
| Só em formação: ter notas de uma versão anterior, que arredondava o IVA de cada uma | 1,66 euros, numa fatura de 225,56 sem IVA com 226 notas anuladas | 0,82 euros, com 178 dessas notas. É menos de meio cêntimo por nota |

Não encontrámos na Portaria n.º 302/2016 uma regra que ligue os totais de um documento à soma das suas linhas, e o esquema oficial aceita a diferença. Isso não prova que a AT a aceite. Nem o Código do IVA (artigo 78.º, n.os 2 e 3) nem o Despacho (3.2.7) preveem uma tolerância. Recusar essas notas deixava o cliente sem o crédito, e recusar a anulação deixava válida uma nota errada. Por isso saem. O IVA a menos fica a favor do Estado: quem emite deixa de o recuperar.
A leitura contrária é cada nota arredondar só as suas linhas. A última podia passar o total da fatura, e era recusada, ou deixava cêntimos por creditar.

**7.2. Um abatimento no preço conta para a quantidade creditada?** O Código do IVA separa a devolução de mercadorias dos abatimentos e descontos (artigo 78.º, n.º 2). O Despacho manda controlar as quantidades e os valores (3.2.7), mas não diz como em cada caso, e o SAF-T não tem um campo que os distinga.
Por agora, não conta. Cada linha de uma nota de crédito diz se as unidades foram devolvidas. Só essas gastam quantidade, e as duas gastam valor. No SAF-T, um desconto sai com as unidades a que se aplica e o que se tirou ao preço de cada uma.

**7.3. Uma nota de crédito pode tirar o que uma nota de débito acrescentou, ou corrigir a própria nota de débito?** A Portaria n.º 302/2016 só prevê a referência a uma fatura ou fatura simplificada (anexo I, 4.1.4.19.10.1).
Por agora, não. O limite é o da fatura, e uma nota errada anula-se. Uma linha com uma nota de débito também não muda de taxa enquanto essa nota não for anulada, porque ficava com a taxa errada.

**7.4. Que dados do cliente leva uma nota, se a ficha mudou depois da fatura?** Uma nota tem de identificar o cliente (Código do IVA, artigo 36.º, n.º 6). A lei não diz se é com a morada de hoje, nem o que fazer se a fatura saiu sem NIF e a ficha entretanto o ganhou.
Por agora, leva os da fatura.

**7.5. Em que série vai a nota que tira uma fatura do regime de IVA de caixa?** O Decreto-Lei n.º 71/2013 pede uma série especial para as faturas deste regime (anexo, artigo 6.º, n.º 1), e a AT diz que os documentos retificativos também a têm (pergunta frequente 2769). Mas quando o regime deixa de se aplicar a uma fatura por pagar, é obrigatória uma nota a dizê-lo (artigo 6.º, n.º 6), e nada diz de que lado fica.
**Respondido.** O [Ofício-Circulado n.º 30154/2013](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/instrucoes_administrativas/Documents/IVA-of%20circ%2030154.pdf), ponto V, diz que "o documento a emitir não deve ser uma nota de crédito/débito mas um documento interno", com os elementos do artigo 36.º, n.º 6, do Código do IVA. Não se comunica à AT, mas "deve ser comunicado ao respetivo adquirente". Encontrámo-lo a 30 de dezembro de 2026. O [Ofício-Circulado n.º 25061/2025](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/instrucoes_administrativas/Documents/Oficio_circulado_25061.pdf), ponto 8, diz que se mantém em vigor, "exceto quanto às alterações entretanto introduzidas".
Uma nota está sempre no regime da fatura. O programa ainda não faz esse documento interno.

**7.6. Uma nota de débito pode cobrar unidades que faltaram na fatura por engano?** O Ofício-Circulado n.º 25131/2026 manda emitir uma nota de débito quando se faturou a menos, e dá o exemplo de um valor mal escrito (pontos 1 e 21, exemplo 7). Mas o Despacho não deixa registar transmissões em documentos de retificação (3.3.9), e o programa não distingue uma unidade esquecida de uma venda nova.
Por agora, não. Uma nota de débito só aumenta o preço das unidades que estão na fatura. As que faltaram vão noutra fatura.

**7.7. Uma fatura está "totalmente retificada" quando já não tem valor, ou só quando também não há unidades por devolver?** O Despacho proíbe notas de crédito sobre documentos "já totalmente retificados" (3.3.7), sem dizer o que isso é. Muda o que se faz quando o cliente devolve uma oferta depois de creditado o resto.
Por agora, basta as linhas já não terem valor ([7.1](#pedido-7-notas-de-crédito-e-de-débito)). Uma oferta que o cliente devolva depois já não tem nota. Se o total chegar a zero com unidades de menos de um cêntimo por devolver, elas ainda voltam. Numa fatura toda gratuita, contam as unidades. Se só o IVA foi todo creditado, a fatura ainda tem valor, e aceita outras notas.

**7.8. Com que taxa sai no SAF-T uma nota só de IVA, quando a venda não devia ter imposto?** A AT manda pôr a taxa "que deve ser aplicada" e tirar daí a base: `TaxBase = imposto / (taxa × quantidade)` (pergunta frequente 2958). Se 1000 euros saíram a 23% e deviam ser isentos, há 230 euros a devolver, e nenhuma base vezes 0% dá 230. O esquema também não deixa pôr o motivo de isenção ao lado de uma taxa que não seja zero, e o Ofício-Circulado n.º 25131/2026 pede a menção "IVA - autoliquidação" na nota (exemplo 8), mas não fala do SAF-T.
Por agora, neste caso vai a taxa que foi cobrada: 23%, com uma base de 1000. O motivo é obrigatório e fica para o documento impresso. Nos outros casos vai a taxa certa, como a AT pede, mesmo que a base não seja a da venda: de 23% para 6%, os 170 euros a devolver dão uma base de 2833,33. Está em `motor/src/totals.rs`, em `filed_under`.

**7.9. Como se corrige a região do imposto?** Uma venda de 1000 euros saiu a 23% no continente e devia ter saído a 16% nos Açores. O Ofício-Circulado n.º 25131/2026 só fala de taxas erradas (pontos 22 a 25). Uma nota só pela diferença, de 70 euros, deixava os 230 no continente e tirava 70 aos Açores, que deviam ter 160.
Por agora, uma nota só de IVA não passa de uma taxa para a de outra região ou país. Se a venda saiu sem imposto, ou não o devia ter, passa: a nota leva o imposto todo, e não uma diferença. Nos outros casos, resta creditar tudo e faturar de novo (ponto 65). Está em `motor/src/totals.rs`.

**7.10. Que data de entrega leva uma nota?** O campo `TaxPointDate` é a data em que os bens seguiram ou o serviço foi prestado (Portaria n.º 302/2016, anexo I, 4.1.4.19.9), e numa fatura tem de ser a verdadeira, se for anterior (pergunta frequente 2772). Nenhum dos dois diz qual é numa nota. No ficheiro de demonstração da AT, a nota de débito `1N 8/00001` corrige uma fatura de outubro e leva a data da nota, de dezembro.
Por agora, fica a da nota, como nesse ficheiro, e quem a escreve pode pôr outra. Está em `servidor/src/draft.rs`.

**7.11. A que taxa sai a nota de uma devolução, depois de corrigida a taxa da fatura?** O Ofício-Circulado n.º 25131/2026 diz que os documentos retificativos são "parte indissociável da fatura original" (ponto 3), mas não trata de duas notas seguidas sobre a mesma linha. O exemplo 12 é parecido, e usa a taxa já corrigida, mas é de um cliente que liquida ele próprio o imposto.
Por agora, sai à taxa corrigida. À da fatura, uma venda de 1000 euros corrigida de 23% para 6% devolvia 115 euros de IVA por metade, quando só restam 60. Está em `servidor/migrations/0005_vat.sql`.

**7.12. A taxa da mesma linha pode corrigir-se mais do que uma vez?** Nenhum texto que lemos fala disso.
Por agora, sim. Cada correção parte da taxa que a anterior deixou.

**7.13. Ainda se pode emitir uma nota só de IVA depois do prazo para recuperar o imposto?** Os textos limitam a regularização, a dois ou a quatro anos (Código do IVA, artigos 78.º, n.º 3, e 98.º, n.º 2; ofício, pontos 21 e 27). Não dizem se o documento ainda pode sair.
Por agora, sai. Terá de ser o ecrã a avisar.

**7.14. Uma nota de débito com o IVA que faltou a um consumidor final é proibida, ou só dispensada?** O ofício considera esse imposto incluído no preço, "sem necessidade de retificação da fatura original" (pontos 61 a 63, exemplo 16). A exceção é o preço ter sido acordado ou anunciado sem IVA. Mas o Código do IVA pede um documento retificativo sempre que o imposto muda (artigo 29.º, n.º 7).
Por agora, só sai se alguém disser que é essa exceção, e isso fica registado. Só reconhecemos um consumidor final quando não há NIF. Está em `servidor/src/draft.rs`.

**7.15. Pode anular-se uma nota que uma correção de IVA posterior já teve em conta?** O Despacho só fala de anular um documento que já foi retificado (3.3.8). Uma correção calcula-se sobre o que resta depois das notas anteriores, e as seguintes usam a taxa dela.
Por agora, não: anulam-se da última para a primeira. Uma nota de débito sobre o preço de outra linha não conta, porque a correção não depende dela. Isto obriga a anular também notas mais recentes que podem estar certas, e a pergunta frequente 2764 só fala de anular o que foi "invalidamente emitido". Está em `servidor/migrations/0005_vat.sql`.

**7.16. Em que campo do SAF-T é que uma fatura nova diz qual é a que corrige?** O ofício manda referi-la "expressamente", quando se credita tudo e se fatura de novo (ponto 66), mas não diz como. O campo `References` é para documentos retificativos (Despacho, 1.4), e o `OrderReferences` é para documentos de origem (1.3).
Mas o mesmo ponto 1.3 diz que as faturas que "tiveram origem noutros documentos emitidos, designadamente, faturas" identificam esses documentos no `OrderReferences`. **Lemos que é este:** a fatura nova não é um documento retificativo, porque quem retifica é a nota de crédito.
Por agora, cada linha da fatura nova leva a antiga em `OrderReferences`, com o número e a data, e a nota de crédito leva-a em `References`. O esquema oficial aceita as duas. No PDF diz "Corrige a fatura". O código QR não tem campo para isto. Está em `servidor/src/saft.rs`.

**7.17. Uma nota só de IVA pode ter uma linha que corrige menos de um cêntimo?** Em dez linhas de 1,10 euros a 22%, que deviam ser a 23%, faltam 0,11 euros, e cada linha corrige 0,011. O Ofício-Circulado n.º 25131/2026 manda corrigir a taxa (pontos 23 e 25), mas não fala do arredondamento.
Por agora, sim, se a nota, no total, corrigir pelo menos um cêntimo. O SAF-T leva o valor exato de cada linha, e o PDF mostra-o ao cêntimo, por isso pode mostrar zero. Está em `motor/src/totals.rs`.

**7.18. Que diz uma nota de crédito sobre unidades faturadas a mais, que nunca foram entregues?** Faturaram-se 10 e entregaram-se 8. Não é uma devolução nem um abatimento no preço, que são as causas do artigo 78.º, n.º 2, do Código do IVA. É uma fatura inexata, do n.º 3, com outro prazo. A nota deve mencionar o que altera na fatura (artigo 36.º, n.º 6), e aqui é a quantidade. Nenhum texto que lemos diz com que palavras, e o SAF-T não tem um campo para isso.
Por agora, a nota sai como devolução, porque as unidades deixam de se poder devolver outra vez, e quem a escreve diz no motivo que foram faturadas a mais. O PDF mostra as duas coisas, e a palavra "devolução" não é verdade. Está em `servidor/src/print.rs`.

**7.19. O prazo de cinco dias úteis para as devoluções abrange as notas de crédito?** O artigo 36.º, n.º 3, do Código do IVA manda emitir "guias ou notas de devolução" até ao 5.º dia útil seguinte à devolução. O n.º 6 separa-as dos "outros documentos retificativos de faturas". Nós fazemos as devoluções com notas de crédito, como na pergunta frequente 2785.
Por agora, o programa não recusa nem confere nada, porque não sabe em que dia foi a devolução. O contrato manda o ecrã avisar deste prazo.

**7.20. Uma fatura nova no lugar de outra conta como atrasada?** O Código do IVA dá cinco dias úteis para emitir a fatura (artigo 36.º, n.º 1, alínea a)). A primeira saiu a tempo, mas a que a corrige pode sair meses depois. O Ofício-Circulado n.º 25131/2026 aceita-a (pontos 65 e 66) e não fala de prazo.
Parece-nos que não devia contar, mas nenhum texto que lemos o diz. Por agora, o programa não recusa nem avisa, e a fatura nova mostra a data em que a venda aconteceu.

**7.21. Em que declaração do IVA entram a nota de crédito e a fatura nova?** As duas têm a data em que saíram, mas a venda pode ser de um período anterior. O [Ofício-Circulado n.º 25131/2026](https://info.portaldasfinancas.gov.pt/pt/informacao_fiscal/legislacao/instrucoes_administrativas/Documents/Oficio-circulado-25131-2026.pdf) manda a fatura nova indicar a data da entrega, "salvaguardando o momento da exigibilidade do imposto" (ponto 66). E quando um NIF errado se corrige anulando a fatura, a declaração não muda, mesmo que já tenha seguido (ponto 4 e exemplo 1).
**Lemos que aqui é igual:** o imposto continua a ser do período da venda, e as duas juntas não mudam a declaração. O ponto 4 só fala da anulação, e o ofício não diz em que campos se põem a nota e a fatura nova.
Por agora, o ecrã diz esta leitura e manda confirmá-la com o contabilista. No SAF-T, cada uma sai no mês da sua data.
