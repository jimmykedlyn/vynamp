# ADR-027 — decoder CELT próprio e escopo Opus da TASK-E01-13

- **Status:** Aceita pelo mantenedor em 2026-12-09; emendada pela [ADR-029](ADR-029-opus-via-symphonia.md) em 2026-12-22 — item 4 (proibição de crates de decoder) revogado; demais itens válidos; pendente de integração em `develop`
- **Data:** 2026-12-09
- **Decisor:** jimmykedlyn

> **Emenda aceita em 2026-12-22:** [ADR-029](ADR-029-opus-via-symphonia.md) revoga
> exclusivamente o item 4 (proibição de crates externos e decoders de terceiros) — o
> decoder Opus da E01-13 passa a ser um adapter sobre o crate symphonia (pure-Rust, MIT).
> Os demais itens permanecem válidos: perfil 48 kHz family 0 mono/estéreo, TOC configs
> 28–31, `output_gain = 0`, validação estrutural antes de anunciar, proveniência, e
> `DECODE-AC-56` como gate obrigatório de SNR >= 90 dB. O corpo abaixo foi preservado
> sem reescrita; o texto do item 4 reflete a decisão revogada.

> A escolha técnica foi delegada pelo mantenedor e está registrada nesta ADR. Enquanto
> esta emenda não integrar `develop`, a implementação deve aguardar; isso não reabre as
> decisões já aprovadas nem autoriza usar biblioteca externa.

## Contexto

A `TASK-E01-13` estava especificada como adapter para Opus CELT-only apoiado por uma
biblioteca externa, e a [ADR-026](ADR-026-decoder-rust-puro-opus.md) propôs explicitamente
`opus-decoder` 0.1.1. O mantenedor decidiu reiniciar a TASK do zero e não usar bibliotecas
externas. A [ADR-011](ADR-011-pilha-propria.md) já estabelece a pilha de áudio própria,
sem terceiros no caminho de reprodução.

A [ADR-025](ADR-025-opus-and-shared-ogg.md) fixa o parser Ogg único e compartilhado, mas
foi escrita com a fronteira de implementação em que E01-12 entrega Ogg/Vorbis e E01-13 só
entrega o adapter. A opção escolhida mantém o parser único: E01-13 estende o demuxer
compartilhado para reconhecer Opus e implementa o decoder CELT próprio na mesma TASK. Não
se cria um segundo parser nem uma TASK de demux separada.

## Decisão aceita

1. A E01-13 é dona, no módulo `vynamp-decode`, da integração Opus no demuxer Ogg
   compartilhado e do decoder próprio para o perfil CELT-only fullband. Ela estende
   `vynamp-decode-ogg`, cuja estrutura de páginas já é compartilhada com Vorbis; não cria
   parser Ogg paralelo. E01-14 continua dependente da E01-13 e reutiliza essa infraestrutura
   para SILK e modo híbrido.
2. O perfil que a E01-13 pode anunciar é: taxa de saída de 48 kHz, Opus `mapping_family`
   0, mono ou estéreo, `output_gain` igual a zero e todo packet de áudio com configuração
   TOC 28–31 (CELT-only fullband). `OpusHead.input_sample_rate` é informativo conforme a
   RFC 7845 §5.1: não determina a taxa de saída Opus e não pode ser exigido como 48 kHz;
   o valor zero ou qualquer outra taxa declarada não muda o perfil de saída 48 kHz. A opção
   de geração `-application audio` não basta para provar o perfil: antes de abrir/anunciar o
   stream como suportado, o demuxer/registry valida a estrutura e o framing de todos os
   packets de áudio do logical stream selecionado e verifica que todos os TOCs satisfazem o
   perfil. Um packet CELT válido no início não autoriza PCM antes de detectar um packet
   posterior incompatível. Perfil reconhecido porém fora desses limites, incluindo SILK,
   híbrido, multistream, outra família de mapping, ganho não-zero ou configuração de codec
   fora de escopo, resulta em erro tipado `Unsupported` antes de emitir PCM; framing ou
   packet malformado resulta `Invalid`.
3. Framing de packet é validado segundo RFC 6716 §§3.1–3.4, incluindo frame codes 0–3,
   comprimentos, padding, contagem de frames e limite de duração de 120 ms. O decoder recebe
   somente packets validados e não conhece páginas Ogg. O demuxer permanece dono de CRC,
   sequência, lacing, continuação, montagem de packets, cabeçalhos e granule positions.
4. Não se adicionam crates externos, bibliotecas nativas, FFI, C/C++, dependências de build
   ou runtime, nem decoder de terceiros ao caminho da E01-13. Não se adiciona dependência a
   `Cargo.toml` ou `Cargo.lock` para esta implementação. FFmpeg pode ser usado somente como
   ferramenta externa de desenvolvimento para gerar fixtures e referências; testes são
   offline e não o executam.
5. A implementação é independente e baseada no comportamento normativo publicado, não uma
   adaptação de implementação de terceiros. RFC 6716 §1 identifica o Appendix A como a
   referência normativa primária para o decoder; portanto, ele deve ser consultado, e esta
   implementação **não** será chamada de clean-room estrito, pois o texto normativo inclui
   código de referência. É proibido copiar/adaptar código, estrutura ou comentários de
   libopus, FFmpeg ou crates. Valores ou tabelas do Appendix A só podem ser transcritos
   quando necessários e após registrar procedência por símbolo, derivação/extração,
   precisão/arredondamento e licença. Qualquer trecho de código extraído deve preservar o
   aviso Simplified BSD aplicável; a licença do RFC não autoriza conteúdo de terceiros.
   Dúvida de origem ou redistribuição bloqueia o componente afetado, sem reduzir AC-56.
6. Não há prova de viabilidade barata separada do trabalho de decoder: um spike que passe
   AC-56 sem decoder externo teria de implementar e validar CELT completo, duplicando a
   entrega e criando o risco de transportar protótipo não revisado para produção. Portanto,
   não se exige spike descartável nem se usa o resultado antigo de 79,56 dB como evidência.
   A primeira implementação CELT é incremental, guiada por testes TDD, e usa a fixture
   completa de AC-56 como gate obrigatório de integração antes de registrar/anunciar CELT
   como suportado ou declarar a TASK pronta. O decodificador de produção permanece sem
   capability Opus até atingir literalmente AC-56; se a métrica falhar, a implementação
   não é anunciada nem aceita e AC-56 não é reduzido. A reconstrução estéreo segue o
   Appendix A do RFC 6716. A permissão RFC 8251 §10 para omitir uma inversão de fase
   refere-se ao downmix para mono como workaround e não é uma variante de reconstrução
   estéreo para comparar SNR; portanto, não se aplica nem pode ser selecionada para
   favorecer o oráculo. Cobrir as bandas de intensidade estéreo com vetor sintético
   determinístico. O alinhamento permitido é somente pelo pre-skip e end trim declarados e
   validados, sem busca de correlação. Calcular SNR global sobre todos os samples trimados e canais, sem
   excluir janelas silenciosas:
   `10*log10(sum(ref[i]^2)/sum((ref[i]-decoded[i])^2))`. Referência sem energia é inválida;
   erro zero equivale a SNR infinito. Esse SNR é concordância numérica com o `ref.wav` gerado
   pelo FFmpeg fixado para AC-56, não uma alegação de qualidade perceptual ou tolerância
   geral a codec lossy. Registrar hashes, versão/comandos FFmpeg e o resultado reproduzível
   em teste/relatório.
7. `DECODE-AC-56` e seu texto aprovado permanecem inalterados. Esta ADR não aprova nem
   altera outros critérios de aceite.
8. Esta ADR complementa a ADR-025: o parser Ogg continua único e compartilhado. Ela
   substitui apenas a interpretação de que a E01-13 entrega somente um adapter e de que a
   atribuição de trim/timeline à E17-02 impede a E01-13 de cumprir AC-56. O significado
   temporal normativo fica na ADR-028 e na spec do módulo.
9. A proposta incompatível da ADR-026 é encerrada como rejeitada e não integrada; seu texto
   é preservado como registro histórico, não como autorização de dependência.

## Alternativas consideradas

1. **Decoder CELT próprio e extensão do demuxer Ogg na E01-13 — escolhida.** Cumpre a
   decisão de não usar bibliotecas externas e preserva o parser único; o custo e risco
   técnico do decoder ficam integralmente com o projeto.
2. **Crate Rust ou biblioteca nativa via FFI.** Rejeitada pelo mantenedor: introduz uma
   biblioteca externa no build/runtime ou no caminho de reprodução.
3. **Demux Ogg em TASK separada.** Rejeitada: acrescenta uma etapa e separa o framing do
   container da TASK de codec escolhida. O parser segue compartilhado; só muda seu escopo
   de implementação.
4. **FFmpeg como decoder/runtime.** Rejeitada: não é ferramenta de teste independente e
   violaria a exigência de implementação própria sem bibliotecas externas.

## Consequências

### Positivas

- Nenhuma dependência externa é adicionada ao build/runtime da pilha de decode.
- E01-13 produz a infraestrutura de demux Opus necessária a E01-14 sem duplicar Ogg.
- O perfil anunciado fica verificável por cabeçalhos e TOC de cada packet.
- Proveniência normativa, limites de redistribuição e critério de qualidade ficam explícitos
  antes da implementação.

### Negativas e riscos

- Decoder CELT próprio é trabalho de alto risco técnico, significativamente maior que um
  adapter de biblioteca; não se mantém a estimativa anterior de 2–5 dias.
- O Appendix A é código normativo: evitar cópia não elimina a necessidade de uma auditoria
  cuidadosa de derivação, tabelas e aviso de licença.
- O parser compartilhado muda fora do escopo original da E01-12; AC-55 e Vorbis exigem
  regressão integral.
- Não há gate de spike separado: exigir que um decoder independente passe AC-56 antes da
  implementação de produção duplicaria a entrega. A primeira implementação continua sem
  capability anunciada até o gate de integração AC-56 passar; falha impede declarar a TASK
  pronta e nunca autoriza reduzir o critério.

## Contratos relacionados

- [ADR-011 — pilha de áudio própria](ADR-011-pilha-propria.md)
- [ADR-025 — Opus e demuxer Ogg compartilhado](ADR-025-opus-and-shared-ogg.md)
- [ADR-026 — proposta de decoder externo, encerrada](ADR-026-decoder-rust-puro-opus.md)
- [ADR-028 — coordenadas absolutas e durações locais no decode](ADR-028-timeline-decode-assinada.md)
- [`TASK-E01-13` — Opus CELT-only fullband](../libs/decode/tasks/items/TASK-E01-13.md)
- [`TASK-E01-14` — Opus SILK e híbrido](../libs/decode/tasks/items/TASK-E01-14.md)
