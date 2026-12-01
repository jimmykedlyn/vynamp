# ADR-025 — Opus e demuxer Ogg compartilhado

- **Status:** Aceita
- **Data:** 2026-11-30
- **Decisor:** jimmykedlyn

## Contexto

A [TASK-E01-13](../tasks/backlog.json) entrega o adapter Opus CELT-only para
`vynamp-decode` e depende da [TASK-E01-12](../libs/decode/tasks/items/TASK-E01-12.md),
que entrega Ogg/Vorbis. As duas leem o mesmo container; duplicar framing, montagem de
pacotes e interpretação de granules permitiria que Vorbis e Opus divergissem sobre os
mesmos bytes.

A fronteira precisa manter o container separado do codec e respeitar a API existente do
módulo: `CodecId`, `Track`, `Packet`, `Demuxer` e `CodecDescriptor`. Os critérios de
aceite e a política de timeline, trim e ganho continuam com as TASKs donas; esta ADR
registra somente a decisão estrutural necessária para compartilhar Ogg e registrar Opus.

## Decisão proposta

1. `vynamp-decode-ogg` é o único dono do parsing estrutural de Ogg: páginas, sequência,
   CRC, seleção do logical stream, montagem de pacotes, posições de granule e seek do
   demuxer na timeline que os pacotes declaram.
2. O demuxer identifica o codec pelo cabeçalho de identificação necessário para
   registrar `CodecId` e mantém os cabeçalhos de codec em `Track::codec_private`. Para
   Opus, `OpusHead` e `OpusTags` permanecem disponíveis ao adapter; o crate adapter é
   responsável por validar a configuração suportada e criar o decoder.
3. O decoder Opus consome `Track` e `Packet`; não recebe páginas, lacing, serials ou
   outros detalhes de Ogg. `CodecId::Opus` é a identidade do codec no contrato comum.
4. A TASK-E01-13 limita sua entrega ao perfil CELT-only fullband. A TASK-E01-14 é dona
   de SILK e do modo híbrido. Esta ADR não amplia os critérios de aceite nem o suporte
   de perfil de nenhuma das duas TASKs.
5. Esta ADR não decide o significado público de `Track::delay`, `Track::padding`, a
   tradução para a timeline exposta por `Reader`, nem o tratamento de `output_gain` ou
   outros ganhos/DRC. Esses contratos pertencem à
   [TASK-E17-02](../libs/decode/tasks/items/TASK-E17-02.md); os adapters devem seguir a
   decisão dela quando implementada. O demuxer fornece dados do container pelo contrato
   existente, sem definir essa política.

A decisão é estrutural: compartilhar o parsing Ogg e manter os cabeçalhos de codec
acessíveis ao adapter, sem transformar esta ADR em especificação de perfil, trim ou
ganho.

## Alternativas consideradas

1. **Um parser Ogg separado dentro do adapter Opus.** Rejeitada: duplica framing,
   montagem de pacotes, granules e seek, embora Vorbis e Opus usem o mesmo container.
2. **Uma abstração genérica de containers antes de existir necessidade.** Rejeitada:
   amplia a API pública sem um segundo container que a justifique; o compartilhamento
   fica no demuxer Ogg e nos contratos comuns já existentes.
3. **Fazer o adapter/decoder analisar páginas Ogg e extrair os cabeçalhos Opus.**
   Rejeitada: acopla o codec ao container e duplica parsing estrutural; além disso,
   `CodecId` e `Track` são construídos pelo demuxer antes de `CodecDescriptor::make`.
4. **Fazer o demuxer implementar o decoder ou decidir a política de trim/gain.**
   Rejeitada: mistura responsabilidades de container, codec e timeline/ganho, e
   anteciparia decisões atribuídas a `TASK-E17-02`.

## Consequências

### Positivas

- Um parser único mantém framing, montagem de pacotes, granules e seek de Ogg
  consistentes entre seus codecs.
- O decoder Opus permanece independente de páginas Ogg e recebe a configuração de codec
  pela interface `Track` já existente.
- A fronteira entre identificação do codec no demuxer e validação de configuração no
  adapter fica explícita e rastreável.
- A ADR não antecipa a política de `Reader`, trim, `output_gain` ou DRC que pertence a
  outra TASK.

### Negativas

- O demuxer Ogg é componente compartilhado; mudanças nele podem afetar Vorbis e Opus e
  precisam respeitar os owners e critérios das TASKs correspondentes.
- O demuxer precisa reconhecer o cabeçalho de identificação e preservar os cabeçalhos
  de codec em `Track::codec_private`; isso exige teste de integração entre demuxer e
  adapter.
- Esta decisão não resolve, por si só, a política de trim/gain nem certifica os perfis
  Opus; essas questões continuam pendentes das TASKs e critérios de aceite que as
  possuem.

## Verification::Oracle

A verificação compara o PCM com um oráculo independente da implementação.
**FFmpeg é somente oráculo de desenvolvimento** para gerar ou conferir referências
locais; não é dependência de runtime e não substitui as fixtures, os critérios de aceite
ou a análise de erro do projeto.

## Contratos relacionados

- [`vynamp-decode` — API de `Reader`, `Track`, `Packet` e `CodecId`](../libs/decode/specs/decode.md)
- [`vynamp-decode` — formatos, Ogg/Vorbis e Opus planejados](../libs/decode/specs/formatos.md)
- [`TASK-E01-12` — Ogg demux + Vorbis](../libs/decode/tasks/items/TASK-E01-12.md)
- [`TASK-E01-13` — Opus CELT-only fullband](../libs/decode/tasks/items/TASK-E01-13.md)
- [`TASK-E01-14` — Opus SILK e híbrido](../libs/decode/tasks/items/TASK-E01-14.md)
- [`TASK-E17-02` — trim, ganho e timeline por codec](../libs/decode/tasks/items/TASK-E17-02.md)
