# Serviços externos

O que o programa tem de oferecer para que outros serviços trabalhem com ele sem o alterar. Vale para os [nossos serviços pagos](../README.md#o-que-é-aberto-e-o-que-é-pago), para quem aloja o programa e para quem faz uma integração. **Nada disto está feito**, exceto onde se diz o contrário.

## A fronteira

- Um serviço externo é outro programa, noutro processo. Fala com a aplicação só pela API pública e pelos webhooks.
- Nunca abre a base de dados nem o socket da assinatura. Quem abre esse socket consegue assinar documentos.
- Não usa `servidor/`, `assinatura/` nem `web/` como biblioteca.
- Os nossos serviços não têm atalhos. Se um pedido não existir na API pública, junta-se à API pública.
- **A aplicação não vende nem anuncia os nossos serviços pagos.** Contratam-se fora dela. Para o Cyber Resilience Act, um programa gratuito através do qual se vendem outros serviços pode contar como produto comercial, com as obrigações de um fabricante. O exemplo da Comissão é uma VPN de código aberto que deixa pagar servidores adicionais ([C/2026/6013](https://eur-lex.europa.eu/legal-content/PT/TXT/?uri=OJ:C_202606013), ponto 54, exemplo 15, lido a 27 de dezembro de 2026). A orientação diz "pode", e escolhemos o lado mais estrito.

## O que a API precisa

| Requisito | Porquê |
|---|---|
| Uma credencial por empresa, que se pode revogar e que só cria e altera rascunhos | Hoje, qualquer membro ativo de uma empresa pode emitir (`servidor/src/issue.rs`) |
| Guardar quem criou o rascunho, e se foi uma pessoa ou um serviço | Hoje só fica registado quem emitiu |
| Ler séries, clientes e artigos | Um rascunho aponta para fichas que já existem |
| Validar um rascunho sem o emitir, e dizer que linha e que campo estão errados | Hoje os erros só aparecem ao emitir, e sem a linha |
| Recusar à entrada valores que não sejam decimais exatos em texto | A base de dados aceita `NaN` num rascunho, e só a emissão o recusa |
| Exigir a impressão digital do rascunho para o alterar | Hoje fica a última gravação, mesmo que apague a de outra pessoa |
| Repetir um pedido sem criar dois rascunhos, nem trazer de volta um que foi apagado | O identificador já pode vir de quem pede, mas um rascunho apagado pode voltar |

## O que precisa quem aloja

- **Um programa que se instala e se configura.** Hoje, `servidor/` é só uma biblioteca.
- **Modo real por configuração.** Depois da certificação, a versão publicada tem de servir para faturas reais sem se alterar o código. Sem certificado e chave, fica em modo de formação. Hoje, a base de dados só aceita séries de formação.
- **Listar as empresas**, para a verificação diária e para as cópias. Hoje, nenhuma das duas contas da base de dados o consegue.
- **Voltar a abrir uma empresa** que parou por falha de integridade, com um comando que deixe registo.
- **Cópias de segurança e recuperação** (Despacho n.º 8632/2014, pontos 2.5 e 3.1.2).
- **Exportar tudo.** O SAF-T só leva os documentos emitidos e as fichas que eles usam. Quem sai também leva o resto.

## Por decidir

- **Onde se guardam as despesas.** A base de dados só conhece documentos de venda. Sem isso, um serviço que leia despesas não tem onde as gravar.
- **Assinar noutra máquina.** O servidor só fala com o programa de assinatura por um socket Unix, que não sai da máquina. Depende também das dúvidas 1.1 e 1.2 em [duvidas-at.md](duvidas-at.md).
- **Emissão automática.** Não existe enquanto a AT não responder à dúvida 1.3.
