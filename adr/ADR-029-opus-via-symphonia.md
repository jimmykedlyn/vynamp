# ADR-029 — decoder Opus via adapter symphonia

- **Status:** Aceita pelo mantenedor em 2026-12-22; pendente de integração em `develop`
- **Data:** 2026-12-22
- **Decisor:** jimmykedlyn

> Emenda de status às ADRs [ADR-027](ADR-027-opus-celt-proprio.md) e
> [ADR-025](ADR-025-opus-and-shared-ogg.md). Revoga um único item da ADR-027 (a proibição
> de crates de decoder) e registra como dívida a unificação do parser Ogg. Não reabre
> perfil, critérios de aceite nem a decisão da [ADR-011](ADR-011-pilha-propria.md).

## Contexto

A [TASK-E01-13](../libs/decode/tasks/items/TASK-E01-13.md) implementava, sob a
[ADR-027](ADR-027-opus-celt-proprio.md), um decoder CELT próprio em Rust para o perfil
CELT-only fullband, sem dependências externas. A implementação incremental avançou por
vários commits (decodificador de intervalos, energia coarse/fine, alocação de bits e
decodificação PVQ do RFC 6716 Appendix A), mas o caminho até o gate `DECODE-AC-56`
(SNR >= 90 dB contra o FFmpeg fixado) segue de alto risco e custo: restam reconstrução
estéreo, planeamento de bandas, anti-collapse, janelas e desotação, entre outros blocos.
O mantenedor reconsiderou a proibição de crates de decoder para Opus e decidiu adotar o
crate **symphonia** (pure-Rust, licença MIT), que já entrega um decoder Opus completo e
mantido por terceiros.

A decisão exige reavaliar dois contratos:

1. **ADR-027 item 4** proibia crates externos e decoders de terceiros no caminho da
   E01-13. Esse item é revogado; os demais itens (perfil 48 kHz family 0 mono/estéreo,
   TOC configs 28–31, `output_gain = 0`, validação estrutural antes de anunciar, e
   `DECODE-AC-56` como gate de SNR >= 90 dB) permanecem válidos.
2. **ADR-025** fixa um único parser estrutural Ogg compartilhado entre Vorbis e Opus.
   Com a troca do decoder, é preciso decidir quem demuxa Opus: o parser compartilhado
   estendido (como já especificado) ou o demuxer Ogg do próprio symphonia
   (`symphonia-bundle-ogg`), criando um demuxer Ogg dedicado para streams Opus.

## Decisão aceita

1. **O decoder Opus da E01-13 passa a ser um adapter sobre o crate `symphonia`
   (pure-Rust, MIT).** O crate entra como dependência do workspace do `vynamp-decode`,
   conforme a política geral de dependências. O item 4 da ADR-027 fica revogado
   exclusivamente nesse ponto. A exceção à [ADR-011](ADR-011-pilha-propria.md) é nominal,
   delimitada ao decoder Opus e não autoriza terceiros em outros componentes do caminho
   de reprodução.
2. **O parser Ogg permanece o compartilhado, estendido pela E01-13.** A fronteira da
   ADR-025 não muda: `vynamp-decode-ogg` continua o único dono de páginas, CRC,
   sequência, lacing, seleção de logical stream, montagem de packets, cabeçalhos e
   granule positions; o adapter traduz `Track`/`Packet` validados para os tipos do
   symphonia e devolve PCM. Vorbis segue no mesmo parser. **A unificação de Opus e
   Vorbis sobre um só caminho de demux permanece a direção, e a diferença de stack do
   decoder é dívida registrada** (registrada aqui e, na sequência, na spec da TASK).
   Essa escolha é de design desta ADR, com justificativa e alternativas abaixo.
3. **O trabalho CELT já commitado não integra `develop`.** Os commits `6b409ea`,
   `a750b77` e `aab8f34` (API temporal da ADR-028, alocação de bits, PVQ, decodificador
   de intervalos, energia, entropia) permanecem na branch local da TASK
   `feature/task-e01-13-claude-celt-fullband` como histórico da alternativa
   implementada; o código não é reintroduzido pela TASK. **A decisão e a API temporal da
   [ADR-028](ADR-028-timeline-decode-assinada.md), porém, permanecem válidas e
   integradas**: o contrato de coordenadas absolutas assinadas e durações locais vale
   para o adapter symphonia exatamente como valia para o decoder próprio.
4. **`TASK-E01-14` (SILK e híbrido) passa a ser coberta pelo symphonia**, que decodes
   SILK-only, híbrido e CELT pelo mesmo decoder. **Recomendação registrada:** a E01-14
   vira **TASK de validação/repin**, não de implementação de codec — seu trabalho passa a
   ser gerar as fixtures do `DECODE-AC-57` (SILK-only e híbrido), validar TOC configs
   0–11/12–15, SNR >= 80 dB, `frames()` e seek, e registrar a cobertura do symphonia. A
   alternativa de cancelá-la foi rejeitada porque os critérios de aceite e o oráculo
   FFmpeg continuam necessários e a TASK é o lugar normativo deles. A reescrita do
   texto da TASK é PR de spec separado e não parte desta ADR.
5. **`DECODE-AC-56` mantém o texto aprovado, agora medido contra a saída do adapter
   symphonia.** O gate não muda: SNR >= 90 dB contra o `ref.wav` do FFmpeg fixado,
   perfil 48 kHz family 0 mono/estéreo, TOC 28–31, `output_gain = 0`, validação antes de
   anunciar, e a política da ADR-028 para trim/timeline. **Se a métrica falhar com o
   symphonia, a TASK não entrega** — não há redução de critério. A alternativa nessa
   contingência é revisar esta decisão novamente (voltar a discutir decoder), e isso é
   registrado deliberadamente como consequência negativa: uma revisão de decisão sob
   pressão de entrega tende a relaxar o portão em vez de resolver a causa raiz; a saída
   correta é tratar a falha como achado técnico (versão, parâmetros, bugs do symphonia)
   e, persistindo, trazer a revisão ao mantenedor por ADR nova, sem alterar AC-56.

## Alternativas consideradas

1. **Adapter symphonia sobre o parser Ogg compartilhado — escolhida.** Preserva a
   decisão estrutural da ADR-025 (um só parser para Vorbis e Opus), reutiliza a lógica
   de granule/pre-skip/end trim já aprovada pelos gates `DECODE-AC-58`/`-59` e mantém a
   ADR-028 como contrato temporal único. O symphonia é aproveitado onde ele entrega
   valor real (o decoder Opus, inclusive SILK e híbrido), não onde o projeto já tem
   contrato aprovado e testado (o container).
2. **Demuxer Ogg do symphonia (`symphonia-bundle-ogg`) dedicado a Opus.** Rejeitada:
   duplica parsing estrutural de Ogg (CRC, sequência, lacing, granule, seek) que a
   `vynamp-decode-ogg` já entrega e que foi validado por `DECODE-AC-58`/`-59`; quebra a
   decisão estrutural da ADR-025 sem necessidade — o ganho de adotar o symphonia está no
   decoder, não no container; e obriga a replicar ou abandonar a semântica temporal da
   ADR-028 num segundo demuxer. Fica registrada aqui como a alternativa que a direção
   original do mantenedor apontava; se a integração do adapter sobre o parser
   compartilhado revelar fricção impraticável (por exemplo, o decoder do symphonia
   exigir estado ou metadados que só o demuxer dele produz), esta alternativa é a
   candidata natural de uma revisão futura — por ADR nova, nunca por código.
3. **Manter o decoder CELT próprio até concluir.** Rejeitada pelo mantenedor: o custo
   restante (reconstrução estéreo, planeamento, anti-collapse, janelas) não se justifica
   frente a um decoder de terceiros que já cumpre o perfil, e o risco de não atingir
   AC-56 dentro do prazo da TASK permanece alto.
4. **Cancelar a E01-14** (em vez de convertê-la em validação/repin). Rejeitada: os
   critérios `DECODE-AC-57` e o oráculo continuam necessários; cancelar perde o registro
   normativo e a fixture de SILK/híbrido que o corpus do módulo exige.

## Consequências

### Positivas

- O decoder Opus deixa de ser o item de maior risco técnico do decode; SILK, híbrido e
  CELT passam a ser cobertos por código de terceiros mantido upstream.
- A fronteira container/codec da ADR-025 e o contrato temporal da ADR-028 sobrevivem
  intactos; nenhum tipo de domínio atravessa fronteira de repo (o adapter fala
  primitivos e tipos do symphonia, isolados dentro do crate).
- A E01-14 perde a maior parte do custo de implementação e vira validação.
- O gate AC-56 continua medindo a qualidade real do caminho de produção.

### Negativas e riscos

- **Terceiro no caminho de reprodução:** exceção nominal e revogável à política da
  ADR-011; auditoria de licença e da árvore de dependências do symphonia passa a ser
  exigência do PR de implementação.
- **Acoplamento à API interna do symphonia:** o adapter traduz `Track`/`Packet` para
  `symphonia-core`; mudanças de versão do crate podem exigir ajuste. Versão é pinada no
  `Cargo.toml` e a atualização é trabalho próprio, com regressão de AC-56.
- **Dívida de unificação:** Opus e Vorbis dividem o parser, não o decoder; a diferença
  de stack entre os dois codecs está registrada como dívida, não como arquitetura
  definitiva.
- **Contingência registrada:** se AC-56 falhar com o symphonia, a alternativa é revisar
  a decisão de novo — risco conhecido de decisão sob pressão, mitigado pela exigência de
  ADR nova para qualquer mudança.
- **Trabalho CELT abandonado:** o esforço já investido (intervals, energia, alocação,
  PVQ) permanece só como histórico de branch; parte dele não é reaproveitável pelo
  adapter.

## Contratos relacionados

- [ADR-011 — pilha de áudio própria](ADR-011-pilha-propria.md) — exceção nominal para o
  decoder Opus
- [ADR-025 — Opus e demuxer Ogg compartilhado](ADR-025-opus-and-shared-ogg.md) — parser
  único mantido; dívida de unificação registrada
- [ADR-026 — proposta de decoder Rust puro, encerrada](ADR-026-decoder-rust-puro-opus.md)
  — histórico; `opus-decoder` 0.1.1 não é o crate adotado
- [ADR-027 — decoder CELT próprio e escopo Opus da E01-13](ADR-027-opus-celt-proprio.md)
  — item 4 revogado por esta ADR; demais itens válidos
- [ADR-028 — coordenadas absolutas e durações locais no decode](ADR-028-timeline-decode-assinada.md)
  — válida e integrada; contrato temporal do adapter
- [`TASK-E01-13` — Opus CELT-only fullband](../libs/decode/tasks/items/TASK-E01-13.md)
- [`TASK-E01-14` — Opus SILK e híbrido](../libs/decode/tasks/items/TASK-E01-14.md) —
  recomendação de reescopo para validação/repin (PR de spec separado)
