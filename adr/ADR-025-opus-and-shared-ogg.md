# ADR-025 — Opus e demuxer Ogg compartilhado

- **Status:** Aceita em 2026-11-30; emendada pelas ADRs [ADR-027](ADR-027-opus-celt-proprio.md) e [ADR-028](ADR-028-timeline-decode-assinada.md), aceitas pelo mantenedor em 2026-12-09, e pela [ADR-029](ADR-029-opus-via-symphonia.md), aceita em 2026-12-22; integrada em `develop`
- **Data:** 2026-11-30
- **Decisor:** jimmykedlyn

## Contexto

A [TASK-E01-13](../tasks/backlog.json) entrega a extensão Opus CELT-only do demuxer
compartilhado e o decoder próprio para `vynamp-decode`; depende da
[TASK-E01-12](../libs/decode/tasks/items/TASK-E01-12.md), que entrega Ogg/Vorbis. As
TASKs leem o mesmo container; duplicar framing, montagem de pacotes e interpretação de
granules permitiria que Vorbis e Opus divergissem sobre os mesmos bytes.

A fronteira precisa manter o container separado do codec e respeitar a API existente do
módulo: `CodecId`, `Track`, `Packet`, `Demuxer` e `CodecDescriptor`. Os critérios de
aceite e a política de timeline, trim e ganho continuam com as TASKs donas; esta ADR
registra somente a decisão estrutural necessária para compartilhar Ogg e registrar Opus.

> **Emenda aceita em 2026-12-09; integração já ocorrida:** [ADR-027](ADR-027-opus-celt-proprio.md)
> e [ADR-028](ADR-028-timeline-decode-assinada.md) atualizam a decisão para que a mesma TASK
> E01-13 estenda o demuxer Ogg compartilhado e implemente CELT próprio, sem biblioteca
> externa, usando coordenadas assinadas para timestamps absolutos e durações não assinadas
> para spans locais. As seções seguintes foram atualizadas para refletir a decisão vigente.
>
> **Emenda aceita em 2026-12-22:** [ADR-029](ADR-029-opus-via-symphonia.md) revoga a
> implementação de decoder CELT próprio da E01-13, que passa a usar o crate symphonia
> (pure-Rust, MIT) sobre o demuxer Ogg compartilhado, estendido pela E01-13. O parser
> estrutural Ogg continua único e compartilhado (Vorbis e Opus); o decoder Opus via
> symphonia sobre esse parser, com o decoder Vorbis próprio, configura uma diferença de
> stack entre os dois codecs — **a unificação completa é dívida registrada na ADR-029,
> revisável por ADR nova, nunca por código**.

## Decisão aceita

1. `vynamp-decode-ogg` é o único dono do parsing estrutural de Ogg: páginas, sequência,
   CRC, seleção do logical stream, montagem de pacotes, posições de granule e seek.
2. O demuxer identifica o codec pelo cabeçalho e mantém os cabeçalhos de codec em
   `Track::codec_private`; para Opus, preserva `OpusHead` e `OpusTags`. O decoder consome
   `Track` e `Packet`, sem receber páginas, lacing ou serials.
3. `CodecId::Opus` é a identidade comum. A E01-13 implementa decoder CELT próprio e estende
   o demuxer compartilhado; o perfil e a política de dependências estão em ADR-027.
   E01-14 é dona de SILK e híbrido e reutiliza o mesmo demuxer.
4. Delay/pre-skip, padding/end trim, coordenadas absolutas e conversão para a timeline local
   trimada de `Reader` seguem ADR-028 e a spec do módulo. Essa responsabilidade temporal
   necessária ao contrato de E01-13 não é delegada à TASK-E17-02; essa TASK mantém apenas
   seu escopo próprio e não sobrescreve a semântica Ogg/Opus.
5. O perfil anunciado, o tratamento de `output_gain` e os critérios de aceite continuam nos
   documentos donos: ADR-027 e spec/TASK-E01-13. Esta ADR registra a fronteira estrutural
   compartilhada e não relaxa nem substitui esses contratos.

A emenda mantém um só parser estrutural Ogg e explicita que E01-13 é responsável pelo
contrato temporal Opus necessário para cumprir seu critério gapless, enquanto decoder e
container continuam separados.

## Alternativas consideradas

1. **Um parser Ogg separado dentro do decoder Opus.** Rejeitada: duplica framing,
   montagem de pacotes, granules e seek, embora Vorbis e Opus usem o mesmo container.
2. **Uma abstração genérica de containers antes de existir necessidade.** Rejeitada:
   amplia a API pública sem um segundo container que a justifique; o compartilhamento
   fica no demuxer Ogg e nos contratos comuns já existentes.
3. **Fazer o decoder analisar páginas Ogg e extrair os cabeçalhos Opus.**
   Rejeitada: acopla o codec ao container e duplica parsing estrutural; além disso,
   `CodecId` e `Track` são construídos pelo demuxer antes de `CodecDescriptor::make`.
4. **Fazer o demuxer implementar o decoder ou decidir a política de trim/gain.**
   Rejeitada: mistura responsabilidades de container, codec e timeline/ganho. O demuxer
   interpreta metadados de container e entrega posições; o decoder interpreta o codec;
   `Reader` aplica o contrato comum de trim. Para Opus, a E01-13 implementa a semântica
   temporal necessária segundo a ADR-028, sem alterar o escopo próprio da `TASK-E17-02`.

## Consequências

### Positivas

- Um parser único mantém framing, montagem de pacotes, granules e seek de Ogg
  consistentes entre seus codecs.
- O decoder Opus permanece independente de páginas Ogg e recebe a configuração de codec
  pela interface comum.
- A fronteira entre identificação do codec no demuxer e validação de configuração no
  decoder fica explícita e rastreável.
- A emenda fixa a responsabilidade temporal Opus na E01-13 antes da implementação e
  distingue coordenadas absolutas de índices locais trimados.

### Negativas

- O demuxer Ogg é componente compartilhado; mudanças nele podem afetar Vorbis e Opus e
  precisam respeitar os owners e critérios das TASKs correspondentes.
- O demuxer precisa reconhecer o cabeçalho de identificação e preservar os cabeçalhos
  de codec em `Track::codec_private`; isso exige teste de integração entre demuxer e decoder.
- A escolha não certifica por si só os perfis Opus; critérios de suporte e qualidade
  permanecem nos documentos donos.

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
