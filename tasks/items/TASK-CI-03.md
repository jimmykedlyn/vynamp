# TASK-CI-03 — Distinguir submódulos indisponíveis de arquivos ausentes

> TASK de engenharia do umbrella para impedir que um clone parcial transforme
> conteúdo indisponível em falso finding de documentação ou tarefa ausente.

| Campo | Valor |
|---|---|
| ID | `TASK-CI-03` |
| Módulo dono | `vynamp` |
| Repo | `jimmykedlyn/vynamp` |
| REQ coberto | n/a — engenharia/tooling, não requisito de produto |
| Critérios da spec | n/a — TASK transversal do umbrella; critérios abaixo |
| Fase | M1 |
| Prioridade | P0 |
| Estado | planned |
| Papel responsável | `engineering-delivery` |
| Depende de | `TASK-CI-02` |
| Bloqueia | nenhuma |
| Modelo executor | Opus — tooling/validação, conforme `AGENTS.md` §6.1 |
| Esforço | 2–4 dias úteis |
| Risco | médio |

## Entrega

Validação offline de links locais e arquivos de TASK sob submódulos, distinguindo conteúdo indisponível, checkout divergente/parcial e arquivo realmente ausente.

## Contrato de disponibilidade

- O caminho do submódulo vem de `.gitmodules`; SHA esperado vem da entrada do índice do umbrella (`git ls-files --stage -- <path>`), que deve ser única, stage `0`, modo `160000`. O object ID dessa entrada é o gitlink SHA; ausência/duplicidade de entrada é inconclusiva. A validação apenas lê o índice.
- Um checkout é verificável somente se `git -C <path> rev-parse --verify HEAD^{commit}` for exatamente igual ao gitlink SHA e a árvore desse commit puder ser lida localmente. A presença/ausência do destino é consultada na árvore versionada desse SHA, por caminho relativo ao submódulo; arquivo untracked não conta. Destino versionado mas não materializado no working tree é checkout parcial.
- Categorias observáveis: `submodule_unavailable` (diretório ausente ou placeholder vazio), `checkout_partial` (conteúdo/árvore não integralmente materializado ou metadados Git inválidos) e `checkout_divergent` (HEAD diferente do gitlink SHA); `gitlink_unavailable` cobre gitlink ausente/ambíguo ou objeto/árvore não resolvível. Todos são inconclusivos: não afirmam presença/ausência, não geram `Missing link`/`Task Markdown absent`, e fazem o comando terminar com código diferente de zero.
- Havendo inconclusão, cada comando imprime saída textual e resumo JSON `result: inconclusive`, mais `category`, repo/caminho do submódulo e `document` + `target` ou `task_id` afetados. Resultado geral nunca pode ser `passed` se houver inconclusão; sucesso só ocorre se todos os destinos forem verificáveis e sem findings.
- Em checkout verificável, destino presente na árvore e materializado passa; destino ausente da árvore falha nomeando documento/TASK e caminho. `Missing spec` permanece checagem independente, sem herdar nem alterar a política acima.

## Acceptance canônica (cópia do backlog)

a link para destino sob submódulo ausente ou placeholder vazio é inconclusivo, recebe diagnóstico de indisponibilidade e não gera `Missing link`; um checkout verificável no SHA registrado pelo gitlink com destino versionado existente passa sem diagnóstico de indisponibilidade; um checkout verificável no SHA registrado pelo gitlink sem destino versionado falha como `Missing link`, nomeando documento e caminho; um checkout divergente, parcial ou sem SHA/gitlink/objeto local verificável é explicitamente inconclusivo, sem aprovar silenciosamente nem declarar arquivo ausente; uma TASK de submódulo ausente ou placeholder vazio é inconclusiva, recebe diagnóstico de indisponibilidade e não gera `Task Markdown absent`; uma TASK sem Markdown no commit verificável do gitlink falha como `task file absent` e nomeia a TASK; links locais fora de submódulo mantêm a validação atual; fixtures determinísticos podem criar, commitar e fazer checkout de repositórios Git sintéticos temporários usando apenas dados locais, mas não usam rede/fetch nem executam submodule add/init/update/checkout ou qualquer mutação em submódulos reais; a checagem de `Missing spec` permanece separada e inalterada.

## Boundary

Não inicializa, busca, faz checkout, repina nem altera submódulos reais ou seu conteúdo. Não altera a regra, o resultado ou a política de `Missing spec`, que permanece separada. Pode alterar `AGENTS.md` **somente** para documentar a semântica normativa de disponibilidade de submódulos em validações offline descrita nesta TASK; nenhuma outra política, inclusive a regra de branch já integrada, pode ser alterada. Não altera bootstrap de worktrees nem workflows de CI; documentação de bootstrap fica fora do escopo.

## Antes de começar

- [ ] Worktree própria criada pelo `cargo xtask repo worktree`
- [ ] `cargo xtask doctor` respondeu com o plugin Superpowers e discovery disponíveis
- [ ] Baseline autorizado e registrado pelo checador
- [ ] Nenhum submódulo real é inicializado ou buscado pelos fixtures

## Critérios de aceite

| ID | Given | When | Then |
|---|---|---|---|
| `TASK-CI-03-AC-1` | um link relativo aponta para um destino sob submódulo declarado em `.gitmodules`, cujo diretório está ausente ou é placeholder vazio | `check-docs` valida o documento | o destino é explicitamente inconclusivo/indisponível e não gera `Missing link` |
| `TASK-CI-03-AC-2` | um submódulo está materializado no SHA do gitlink e o destino existe na árvore versionada local desse commit | `check-docs` valida o documento | o link passa sem diagnóstico de indisponibilidade |
| `TASK-CI-03-AC-3` | um submódulo está materializado no SHA do gitlink, a árvore desse commit é verificável localmente e o destino não existe nela | `check-docs` valida o documento | a validação reprova como `Missing link` e nomeia o documento e o destino |
| `TASK-CI-03-AC-4` | um submódulo tem diretório com conteúdo mas sem metadados Git válidos, checkout em SHA diferente do gitlink, gitlink ausente ou commit/árvore não verificável localmente | `check-docs` ou o classificador interno é executado | o resultado é explicitamente inconclusivo/divergente/parcial; não aprova silenciosamente nem declara o arquivo ausente |
| `TASK-CI-03-AC-5` | uma TASK pertence a submódulo cujo diretório está ausente ou é placeholder vazio | `check-tasks` valida o backlog | a TASK é explicitamente inconclusiva/indisponível e não gera `Task Markdown absent` |
| `TASK-CI-03-AC-6` | uma TASK pertence a submódulo verificável no SHA do gitlink, cuja árvore local não contém o Markdown da TASK | `check-tasks` valida o backlog | a validação reprova como `task file absent` e nomeia a TASK |
| `TASK-CI-03-AC-7` | o destino é um arquivo do umbrella fora de submódulo | `check-docs` valida o documento | a regra existente para links locais permanece inalterada |
| `TASK-CI-03-AC-8` | as fixtures exercitam todos os cenários acima | os testes terminam | fixtures isoladas podem criar, commitar e fazer checkout de repositórios Git sintéticos temporários usando apenas dados locais; não usam rede/fetch nem executam submodule add/init/update/checkout ou qualquer mutação em submódulos reais; a checagem de `Missing spec` continua separada e inalterada |

## Verificação

| Item | Comando / fixture | Evidência esperada |
|---|---|---|
| Testes RED/GREEN | fixtures determinísticas para os oito critérios em `xtask/src/validate.rs` | os casos ausente/vazio e divergente/parcial distinguem inconclusivo de ausente |
| Regressão | `cargo test --package xtask` | suíte verde no SHA revisado |
| Gate de TASKs | `cargo xtask check-tasks` | sem falsos `task file absent` por submódulo indisponível; ausência real é nomeada |
| Gate documental | `cargo xtask check-docs` | sem falsos `Missing link`; ausência real é nomeada; `Missing spec` permanece independente |
| Fixtures | repositório pai temporário com entrada sintética de índice `160000 <SHA> <caminho>` e dados/repos Git locais de teste | pode criar, commitar e fazer checkout de repositórios Git sintéticos temporários usando apenas dados locais; não usar rede/fetch nem executar submodule add/init/update/checkout ou qualquer mutação em submódulos reais |

## DoD — pronto para review

- [ ] Todos os critérios de aceite com evidência
- [ ] `cargo fmt --all --check` limpo conforme decisão normativa vigente
- [ ] `cargo clippy --all-targets -- -D warnings` limpo
- [ ] `cargo test --package xtask` verde
- [ ] `backlog.json` e este Markdown coerentes
- [ ] Revisão feita por contexto limpo, não pelo implementador
- [ ] PR aberto com template preenchido; CI Gate verde no SHA final
