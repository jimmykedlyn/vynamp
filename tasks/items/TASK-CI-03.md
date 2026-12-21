# TASK-CI-03 — Distinguir submódulos indisponíveis de arquivos ausentes

> TASK de engenharia do umbrella para impedir que um clone parcial transforme
> conteúdo indisponível em falso finding de documentação ou tarefa ausente.

| Campo | Valor |
|---|---|
| ID | `TASK-CI-03` |
| Módulo dono | `vynamp` |
| Repo | `jimmykedlyn/vynamp` |
| REQ coberto | n/a — engenharia/tooling |
| Critérios da spec | n/a — TASK transversal do umbrella |
| Fase | M1 |
| Prioridade | P0 |
| Estado | planned |
| Depende de | `TASK-CI-02` |
| Bloqueia | nenhuma |
| Modelo executor | Opus — tooling/validação |
| Esforço | 2–4 dias úteis |
| Risco | médio |

## Entrega

`check-docs` e `check-tasks` distinguem submódulo indisponível, checkout divergente e arquivo realmente ausente sem inicializar ou buscar conteúdo.

## Acceptance canônica (cópia do backlog)

um link para destino em submódulo ausente ou placeholder vazio é inconclusivo e não gera `Missing link`; um checkout no SHA do gitlink com destino existente passa, e um checkout no SHA do gitlink sem destino falha nomeando documento e caminho; um checkout parcial ou em SHA diferente é explicitamente inconclusivo e não aprova silenciosamente o destino; uma TASK de submódulo ausente ou vazio não gera `Task Markdown absent`, e uma TASK sem Markdown em checkout no SHA do gitlink falha nomeada; links locais fora de submódulo mantêm a validação atual; todos os cenários rodam sem fetch, rede, init, checkout ou alteração de submódulo real; a checagem de `Missing spec` mantém política separada e inalterada.

## Boundary

Não inicializa, busca, faz checkout ou repina submódulos. Não decide se os 20
`Missing spec` do relatório histórico são política válida ou erro: essa checagem
permanece separada. Não altera o bootstrap de worktrees, o `AGENTS.md` ou os
workflows de CI; documentação de bootstrap será uma TASK posterior.

## Antes de começar

- [ ] Worktree própria criada pelo `cargo xtask repo worktree`
- [ ] `cargo xtask doctor` respondeu com o plugin Superpowers e discovery disponíveis
- [ ] Baseline autorizado e registrado pelo checador
- [ ] Nenhum submódulo real é inicializado ou buscado pelos fixtures

## Critérios de aceite

| ID | Given | When | Then |
|---|---|---|---|
| `TASK-CI-03-AC-1` | um link relativo aponta para um destino sob submódulo declarado cujo diretório está ausente ou é um placeholder vazio | `check-docs` valida o documento | o destino é classificado como submódulo indisponível/inconclusivo e não gera `Missing link` |
| `TASK-CI-03-AC-2` | um submódulo está inicializado no SHA registrado pelo gitlink e contém o destino do link | `check-docs` valida o documento | o link passa sem diagnóstico de indisponibilidade |
| `TASK-CI-03-AC-3` | um submódulo está inicializado no SHA registrado pelo gitlink, mas o destino não existe | `check-docs` valida o documento | a validação reprova e nomeia o documento e o destino como `Missing link` |
| `TASK-CI-03-AC-4` | um submódulo tem checkout materializado em SHA diferente do gitlink ou conteúdo parcialmente verificável | `check-docs` ou o classificador interno é executado | o resultado é inconclusivo com diagnóstico explícito de checkout divergente/parcial, sem aprovar silenciosamente nem chamar o arquivo de ausente |
| `TASK-CI-03-AC-5` | uma TASK pertence a submódulo cujo diretório é ausente ou placeholder vazio | `check-tasks` valida o backlog | a TASK é classificada como indisponível/inconclusiva e não gera `Task Markdown absent` |
| `TASK-CI-03-AC-6` | uma TASK pertence a submódulo inicializado no gitlink e o Markdown não existe | `check-tasks` valida o backlog | a validação reprova e nomeia a TASK como `task file absent` |
| `TASK-CI-03-AC-7` | o destino é um arquivo do umbrella fora de submódulo | `check-docs` valida o documento | a regra existente para links locais permanece inalterada |
| `TASK-CI-03-AC-8` | qualquer fixture dos cenários anteriores é executada | o teste termina | nenhum teste faz fetch, rede, init, checkout ou altera submódulo real |

## Verificação

| Item | Comando / fixture | Evidência esperada |
|---|---|---|
| Teste RED/GREEN | testes determinísticos em `xtask/src/validate.rs` para os oito critérios | os testes do placeholder vazio falham antes da implementação e passam depois |
| Regressão | `cargo test --package xtask` | suíte verde no SHA revisado |
| Diagnóstico | fixture com diretório ausente, vazio, checkout válido, arquivo ausente e SHA divergente | categorias e mensagens distinguem indisponível, divergente e ausente |
| Limitação | `Missing spec` mantém teste/resultado separado | nenhuma mudança de política é inferida nesta TASK |

## DoD — pronto para review

- [ ] Todos os critérios de aceite com evidência
- [ ] `cargo fmt --all --check` limpo conforme decisão normativa vigente
- [ ] `cargo clippy --all-targets -- -D warnings` limpo
- [ ] `cargo test --package xtask` verde
- [ ] `backlog.json` e este Markdown coerentes
- [ ] Revisão feita por contexto limpo, não pelo implementador
- [ ] PR aberto com template preenchido; CI Gate verde no SHA final
