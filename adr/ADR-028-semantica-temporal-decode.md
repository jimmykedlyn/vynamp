# ADR-028 — semântica temporal do decode e seek

Versão: 0.1.1 · Data: 2026-12-21 · Estado: especificação proposta, implementação não iniciada.

Status: decisão proposta para aprovação do mantenedor. Esta ADR registra somente a semântica temporal necessária para a futura integração de Opus no `vynamp-decode`; não autoriza por si só a implementação nem altera a TASK-E01-13.

## Contexto

Há uma proposta autorada na spec comum de `vynamp-decode` sobre saída trimada, `delay`, `padding`, `frames()` e `position()`, mas as seções relevantes ainda não foram aprovadas. A TASK-E01-13 contém uma redação conflitante sobre contagem bruta. Enquanto o mantenedor não reconciliar as fontes, nenhuma delas pode ser usada como contrato. A futura infraestrutura Opus não deve fazer o decoder CELT conhecer páginas Ogg ou política de contêiner.

A decisão também precisa deixar explícito que qualquer alteração da API temporal comum deve ser aprovada separadamente antes de tocar o código. A TASK-E01-13 não implementa o demuxer Ogg nem redefine a política de pre-skip/end trim.

## Decisão

1. Esta ADR não aprova uma semântica temporal. `libs/decode/specs/decode.md` §3–§4 permanece em rascunho e há uma contradição não resolvida entre a TASK-E01-13 (que exige `frames()` bruto antes de pre-skip) e a redação da spec sobre timeline trimada. Nenhuma implementação pode escolher um dos comportamentos, alterar a API ou registrar `CodecId::Opus` enquanto o mantenedor não reconciliar essas fontes em uma spec/TASK aprovada.
2. A TASK-E01-13 permanece bloqueada por essa divergência de contrato. O conflito deve ser resolvido por uma mudança documental separada, com critério observável para `Track::frames`, `delay`, `padding`, `Reader::frames()`, `position()` e `seek()`.
3. Até essa resolução, esta ADR não autoriza o decoder CELT a interpretar páginas Ogg, granule positions, pre-skip ou end trim, nem autoriza mudança no demuxer compartilhado ou na API temporal comum.
4. Uma futura decisão sobre coordenadas internas signed, preroll, inferência de end trim ou timeline trimada deve ser registrada em uma emenda desta ADR e nos critérios normativos correspondentes, depois da reconciliação.
5. Uma futura validação de perfil e framing para impedir PCM de um stream incompatível só poderá ser atribuída à infraestrutura Opus/Ogg depois de sua spec/TASK ser aprovada. Esta ADR não aprova essa infraestrutura nem a inclui na TASK-E01-13, e não cria dependência do decoder em outra lib de domínio.

## Alternativas consideradas

- **Alterar a API temporal durante a TASK-E01-13.** Rejeitado: amplia o escopo e contradiz a Boundary atual.
- **Fazer o decoder decidir trim ou granule position.** Rejeitado: mistura codec com contêiner e duplica a política comum.
- **Expor coordenadas absolutas ao `Reader`.** Não decidido: depende da reconciliação da spec e da TASK; esta ADR não escolhe a alternativa.

## Consequências

Positivas:

- Impede que uma implementação escolha silenciosamente entre contratos incompatíveis.
- Mantém o decoder CELT independente do Ogg enquanto a divergência não é resolvida.
- Torna explícita a necessidade de uma aprovação documental antes de qualquer implementação.

Negativas:

- A TASK fica bloqueada até a reconciliação documental, que precisa ser feita antes de qualquer implementação.
- A integração de Opus continua sem suporte anunciado enquanto o contrato não for aprovado.

## Relacionado

- TASK-E01-13 — Issue #105 no repositório `jimmykedlyn/vynamp`.
- `DECODE-AC-56` — `libs/decode/specs/formatos.md` §5, atualmente autorado e não aprovado.
- `libs/decode/specs/decode.md` §3.3–§3.4 e §4, como texto autorado não aprovado; nenhum requisito desses trechos é tratado como contrato por esta ADR.
- ADR-027 — proveniência e licença do decoder CELT próprio.
