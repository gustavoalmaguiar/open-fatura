# Como trabalhamos

As regras obrigatórias estão no [AGENTS.md](../AGENTS.md). Este documento junta o método e o que já nos custou tempo, para ninguém o descobrir outra vez. Vale para pessoas e para agentes. Se é a tua primeira contribuição, começa pelo [CONTRIBUTING.md](../CONTRIBUTING.md).

Aplica-se por inteiro ao que mexe em dados ou em regras fiscais. Uma correção de texto não precisa disto tudo.

## Uma mudança, do princípio ao fim

1. **Uma cópia só tua.** Cria um `git worktree` a partir de `origin/main`. Duas sessões na mesma pasta estragam o trabalho uma da outra. Se for numa pasta temporária, faz commits cedo: um reinício apaga o que não estiver gravado.
2. **A tabela dos casos, antes do código.** Está em [trace-data-lifecycle](../.claude/skills/trace-data-lifecycle/SKILL.md). Cada caso tem uma fonte: ficheiro e linha, ligação ou resultado de um comando.
3. **Os testes, antes da correção.** Vê-os falhar, e pelo motivo certo. Um teste que passa logo à primeira pode não estar a testar nada. Cada limite tem dois: o caso errado, que é recusado, e o caso legítimo mais parecido, que passa.
4. **Estraga cada proteção de propósito.** Junta-a a [`servidor/sabotages.py`](../servidor/sabotages.py) e corre `scripts/sabotage.py` sobre o código final. Se nada falhar, falta um teste ou a proteção está repetida noutro sítio. Se falhar quase tudo, a sabotagem estraga mais do que devia e não prova nada.
5. **As verificações do AGENTS.md**, com o resultado à vista.
6. **Uma revisão do ramo inteiro**, por quem não escreveu o código. Para cada problema válido, primeiro um teste que falha e só depois a correção. Se rejeitares um ponto, diz porquê e com que fonte.
7. **Outra revisão, se a correção mudou o código.** Repete até não aparecer nada importante. No pull request das notas de crédito foram dez, e quase todas encontraram um problema verdadeiro, às vezes criado pela correção anterior.
8. **Só depois o pull request**, com a tabela em "Como testei".
9. **Lê todas as execuções do CI**, incluindo as de commits que já substituíste. Um teste que falhou e depois passou sozinho tem uma causa: procura-a.
10. **Quem mantém o projeto junta exatamente o commit revisto**, com `gh pr merge <n> --merge --match-head-commit <sha>`, e espera pelo CI da `main`.

**Quando parar de rever.** Se duas revisões pedirem coisas opostas, já não é um erro no código: é uma dúvida da lei. Escreve-a em [duvidas-at.md](duvidas-at.md) e segue.

## Quando a lei não é clara

As ligações estão em [fontes-da-lei.md](fontes-da-lei.md).

1. **Lê o texto original, a secção inteira.** Os resumos exageram. Um deles dizia que certas notas passavam a ser a única forma de corrigir uma taxa errada, e o ofício só dizia que a alternativa ficava mais trabalhosa.
2. **Procura o mais recente.** Os ofícios-circulados mudam a prática sem mudar a lei. O que mais pesou nas notas de crédito tinha cinco meses.
3. **Vê o que faz o ficheiro de demonstração da AT.** Já respondeu a perguntas que os textos deixam em aberto, como a data que uma nota leva.
4. **Separa três coisas:** o que a lei diz, o que a AT respondeu e o que os outros programas fazem. As duas primeiras são fonte, e a lei manda mais. O ficheiro de demonstração só conta onde elas se calam.
5. **Na dúvida, escolhe o lado mais estrito.** Pode-se aliviar mais tarde. Um documento que não devia ter saído já não se desfaz.
6. **Escreve a dúvida**, com o artigo e a escolha provisória, em [duvidas-at.md](duvidas-at.md) e num comentário no código.

## O que já custou tempo

### Postgres

- **Filtra a empresa com `company_id = current_company()`**, tal como está nas regras de acesso. Com um parâmetro, o Postgres escolhe o índice errado quando há muitos documentos.
- **Uma conta dentro do filtro lê a empresa inteira.** As regras de acesso correm primeiro, e `d.number - 1` só é comparado depois. Dentro de um subselect, `(select d.number - 1)`, já usa o índice.
- **Um `coalesce` no filtro também.** Numa página de uma lista, `(saved_at, id) < (coalesce($1, 'infinity'), $2)` lia todas as linhas anteriores. Resolve o valor antes da consulta.
- **Lê a hora depois de bloquear**, com `clock_timestamp()`. `now()` é a hora a que a transação começou.
- **Os bloqueios têm sempre a mesma ordem:** rascunho, fatura, série. Quem mexe numa nota bloqueia também a fatura dela.
- **Cada cursor precisa de um nome próprio.** O `sqlx` guarda as colunas pelo texto da consulta, e dois `fetch` iguais confundem-se.
- **Depois de esperar por um bloqueio, volta a ler quem está a pedir.** A sessão pode ter acabado entretanto.
- **Uma regra de acesso que dá erro só o dá se houver uma linha a esconder.** Sem linhas, a resposta é vazia. Se isso contar, confere a sessão à parte.
- **Uma migração nova tem sempre um número maior do que a última da `main`.** Uma base de dados que já correu a última conta como atualizada, e o programa arrancava sem avisar que lhe falta outra. O `scripts/check_repository.py` recusa um número mais baixo ou repetido. **Antes de juntar, corre-o outra vez com `origin/main..HEAD`**: o CI só viu a `main` de quando correu.
- **Quando uma migração substitui uma função**, as sabotagens da antiga deixam de estragar seja o que for. Aponta-as para a nova.

### Testes

- **O macOS só tem lugar para 32 Postgres ao mesmo tempo** (`kern.sysv.shmmni`). Se o `initdb` falhar sem razão, há testes a mais em paralelo.
- **Datas fixas.** Um teste com o dia de hoje e um ano escrito à mão deixa de funcionar em janeiro.
- **Dois documentos no mesmo segundo** escondem erros de ordem. Se a hora conta, força segundos diferentes.
- **Uma mudança ao acaso pode não mudar nada.** Trocar a primeira letra de uma assinatura por `b` falha uma vez em 64, quando ela já é um `b`.
- **Quem espera por alguma coisa precisa de um limite.** Se a proteção desaparecer, o teste tem de falhar, e não ficar preso.
- **Uma lista feita de memória tem buracos.** As sabotagens pareciam completas até as compararmos com todas as regras das tabelas. De 30 que faltavam, 23 não tinham teste.
- **Uma ferramenta que julga os testes também se testa.** A primeira versão de `scripts/sabotage.py` dava tudo como apanhado quando os testes já falhavam sem se estragar nada.
- **O `cargo` só olha para a data dos ficheiros.** Se repuseres um ficheiro com a data antiga, ele não volta a compilar e continuas a testar a versão anterior.
- **Um guião com `|` esconde falhas.** Usa `set -o pipefail`, ou um commit pode sair com testes a falhar.

### CI

- **`Tests` é a verificação obrigatória.** Não lhe mudes o nome. Não corre testes: só passa se todos os jobs de que depende tiverem passado. Para o GitHub, [um job saltado conta como um sucesso](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/collaborating-on-repositories-with-code-quality-features/troubleshooting-required-status-checks). Por isso corre sempre (`if: always()`) e lê o resultado de cada um.
- **Os testes estão divididos por jobs em `scripts/ci_jobs.py`.** Um pacote novo que lá não esteja faz falhar todos. Um ficheiro de testes novo fica no job do seu pacote sem se fazer nada.
- **Se os testes ficarem lentos**, o limite de 15 minutos não sobe. Vê primeiro no registo que ficheiro demora. Se o tempo for de uma biblioteca, otimiza-a em `[profile.dev.package]`, no `Cargo.toml`. Se for do Postgres, passa o ficheiro para outro job.
- **Um teste mais rápido pode provar menos.** Com o RSA otimizado, a assinatura acabava antes de o programa ser morto a meio, e o teste deu por isso. Ficou de fora.
- **O CodeQL bloqueia** um teste que escreva um NIF ou uma assinatura na mensagem do `assert!`. Também se engana com nomes como `credit_note` e `account`. Muda o nome, não dispenses o alerta. Uma palavra-passe inventada para um teste vai para `servidor/tests/made-up.txt`, e lê-se com `made_up`.

### Medir

- Nunca duas medições ao mesmo tempo, nem a compilar.
- Três voltas, com a variação, e o que mais estava a correr na máquina.
- A memória mede-se num processo só para isso. `scripts/measure-export.py` já o faz.
- Volta a medir se o código mudar depois.
- O motor no browser tem 93 KB comprimidos, medidos a 29 de dezembro de 2026. `scripts/build-wasm.sh` diz o tamanho, e falha acima dos 300.
