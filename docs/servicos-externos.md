# Serviços externos

O que o programa tem de oferecer para que outros serviços trabalhem com ele sem o alterar. Vale para os [nossos serviços pagos](../README.md#o-que-é-aberto-e-o-que-é-pago), para quem aloja o programa e para quem faz uma integração. **Nada disto está feito**, exceto onde se diz o contrário.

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

| Requisito | Porquê |
|---|---|
| Credenciais por empresa, que se podem revogar, cada uma só com as permissões escolhidas. Tem de haver uma que só leia fichas e escreva rascunhos. Exportar o SAF-T é uma permissão à parte | Hoje só há pessoas, com três papéis. Exportar também exige a sessão de uma pessoa (`servidor/src/saft.rs`), por isso falta outro caminho para a API |
| Guardar quem criou o rascunho, e se foi uma pessoa ou um serviço | Hoje só fica registado quem emitiu |
| Ler séries, clientes e artigos | Um rascunho aponta para fichas que já existem |
| Validar um rascunho sem o emitir, e dizer que linha e que campo estão errados | Hoje os erros só aparecem ao emitir, e sem a linha |
| Recusar à entrada valores que não sejam decimais exatos em texto | A base de dados aceita `NaN` num rascunho, e só a emissão o recusa |
| Exigir a revisão do rascunho para o alterar, como já está no [contrato dos ecrãs](contrato.md) | Hoje fica a última gravação, mesmo que apague a de outra pessoa |
| Repetir um pedido sem criar dois rascunhos, nem trazer de volta um que foi apagado | O identificador já pode vir de quem pede, mas um rascunho apagado pode voltar |

## O que precisa quem aloja

- **Um programa que se instala e se configura.** O [programa que responde aos ecrãs](servidor-http.md) já se configura e já deixa entrar as pessoas, mas ainda não emite. Falta também uma versão pronta a instalar.
- **Modo real por configuração.** Depois da certificação, a versão publicada tem de servir para faturas reais sem se alterar o código. Só o alojamento do produtor o pode ligar, até a AT responder à dúvida 1.1. O programa tem de recusar uma chave que não seja a do produtor: o número do certificado é público, e qualquer pessoa consegue criar uma chave. Em todos os outros casos, fica em modo de formação. Hoje, a base de dados só aceita séries de formação.
- **Verificar todas as empresas uma vez por dia.** O [programa](servidor-http.md#sem-ninguém-pedir) já o faz, ao arrancar e depois todos os dias, com a conta `open_fatura_checks`. Essa conta não serve para cópias de segurança, porque só lê uma parte das tabelas.
- **Uma conta só para criar empresas e recuperar acessos.** Hoje, as duas coisas fazem-se com a conta dona das tabelas, que também pode desligar as proteções. Quem aloja não a devia usar todos os dias.
- **Voltar a abrir uma empresa** que parou por falha de integridade, com um comando que deixe registo.
- **Cópias de segurança e recuperação** (Despacho n.º 8632/2014, pontos 2.5 e 3.1.2).
- **Exportar tudo.** O SAF-T só leva os documentos emitidos e as fichas que eles usam. Quem sai também leva o resto.

## Por decidir

- **Onde se guardam as despesas.** A base de dados só conhece documentos de venda. Sem isso, um serviço que leia despesas não tem onde as gravar.
- **Assinar noutra máquina.** O servidor só fala com o programa de assinatura por um socket Unix, que não sai da máquina. Depende também das dúvidas 1.1 e 1.2 em [duvidas-at.md](duvidas-at.md).
- **Emissão automática.** Não existe, e só pode vir a existir se a AT a aceitar (dúvida 1.3).
