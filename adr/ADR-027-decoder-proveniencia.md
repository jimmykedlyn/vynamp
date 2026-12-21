# ADR-027 — decoder CELT próprio: proveniência e licença

Versão: 0.1.0 · Data: 2026-12-21 · Estado: especificação proposta, implementação não iniciada.

Status: decisão proposta para aprovação do mantenedor (relacionada à issue #105, TASK-E01-13). Esta ADR formaliza a fronteira de implementação CELT própria em Rust sem dependências externas; não altera o status de aprovação de AC-56.

## Contexto

A TASK-E01-13 (rastreada pela issue #105 no `jimmykedlyn/vynamp` e pelo `tasks/backlog.json` do umbrella) planeja a entrega de um adapter Opus CELT-only fullband em Ogg, com decoder CELT próprio em Rust. O texto do backlog registra explicitamente:

- Sem crates Opus/CELT externas no produto ou CI normal.
- Um gerador offline com `libopus` pode ser admitido apenas fora do produto e da CI normal, sujeito a aprovação.
- Um oráculo de comparação deve ser definido e congelado antes do primeiro commit de implementação; essa geração ainda é uma etapa futura, não um fato consumado.

O contrato também impõe: nenhuma dependência de terceiros atravessa fronteira de repo; `CodecId::Opus` ainda não existe no `vynamp-decode-core`. O código deve ser autossuficiente em `std` e tipos primitivos. Decisão tomada somente em chat não existe; esta ADR registra a decisão formal.

## Decisão

1. O decoder CELT será implementado em Rust, usando somente `std`, primitivos `f32`, slices e arrays.
2. Zero dependências de crates externas Opus/CELT, C/C++, FFI, processos auxiliares ou bindings indiretos.
3. Um gerador offline de fixtures com `libopus` poderá ser usado, se autorizado pela spec aprovada, exclusivamente para produzir artefatos de teste; ele não entra no build do produto nem na CI normal.
4. `CodecId::Opus` só poderá ser registrado no `vynamp-decode-core` depois que o mantenedor aprovar o critério de aceite e a implementação passar integralmente esse critério.
5. O decoder permanece no repositório `vynamp-decode` e não cria dependência em outra lib de domínio; qualquer integração com `engine` ocorre no consumidor, conforme §1.2 do `AGENTS.md`.
6. A decisão não concede exceção ao §1.4 (primitivas atravessam, domínio não): as APIs de `vynamp-dsp` continuam invariáveis.

## Consequências

Positivas:

- O produto mantém o critério de zero dependências de terceiros no caminho de áudio.
- A proveniência do decoder e a fronteira de dependências ficam registradas antes da implementação.
- A implementação CELT pode ser guiada por TDD dentro do `vynamp-decode`, sem afetar os demais módulos.

Negativas:

- A decisão de licença do decoder (MIT, Apache-2.0, domínio público) ainda não está registrada; o mantenedor deve confirmar e adicionar ao `LEGAL.md` se necessário.
- O gerador offline demanda `libopus` instalado na máquina de fixture generation; isso é documentado como limitação, não como dependência do produto.
- O codec ainda não é anunciado como suportado até a integração completa; o `CodecId::Opus` permanecerá inexistente no registro até passar AC-56.

## Relacionado

- TASK-E01-13 — Issue #105 no repositório `jimmykedlyn/vynamp`.
- `DECODE-AC-56` — critério autorado em `libs/decode/specs/formatos.md` §5; sua aprovação permanece pendente.
- Oráculo de engenharia da preparação E01-13: parâmetros a confirmar contra a spec aprovada antes da implementação.
- ADR-028 — semântica temporal do decode e seek.
- ADR-011 — pilha de áudio própria.
- §1.4 do `AGENTS.md` — primitivas atravessam, domínio não.