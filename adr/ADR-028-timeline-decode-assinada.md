# ADR-028 — coordenadas absolutas e durações locais no decode

- **Status:** Aceita pelo mantenedor em 2026-12-09; pendente de integração em `develop`
- **Data:** 2026-12-09
- **Decisor:** jimmykedlyn

> A escolha técnica foi delegada pelo mantenedor e está registrada nesta ADR. A API
> planejada abaixo ainda depende da integração desta decisão e da spec revisada em
> `develop`; sua aceitação em conversa não muda código antes desse ponto.

## Contexto

A API pública atual do `vynamp-decode` usa `u64` para timestamps de packets, resultado e
alvo de seek do demuxer e limite de preroll do decoder. `Reader` também usa `u64` para a
posição e seek públicos, mas esses valores são índices locais da saída já trimada. Em Ogg
Opus, granule position é uma coordenada absoluta da stream e, após subtrair pre-skip, pode
ser negativa. Comparar esse timestamp absoluto diretamente com `Limits::max_frames`, que
é uma duração, mistura grandezas diferentes e não representa streams recortadas/juntadas.

A [ADR-025](ADR-025-opus-and-shared-ogg.md) deixou trim e timeline para decisões futuras;
a [ADR-027](ADR-027-opus-celt-proprio.md) atribui a interpretação Opus à E01-13. Uma
mudança estrutural na API pública precisa ser decidida antes de alterar código e precisa
preservar a interface local e trimada já oferecida por `Reader`.

## Decisão aceita

1. A API comum distingue coordenada absoluta assinada de duração/índice local:

   | Campo/argumento | Tipo | Unidade e semântica |
   |---|---|---|
   | `Track::timeline_origin` | `i64` | coordenada absoluta do primeiro frame local bruto da faixa |
   | `Packet::pts` | `i64` | coordenada absoluta assinada do primeiro frame local do packet |
   | `Packet::frames` | `u32` | duração local do packet |
   | `Track::frames` | `Option<u64>` | duração local bruta declarada da faixa, antes de delay e padding |
   | `Track::delay`, `Track::padding` | `u32` | durações locais descartadas no início e no fim |
   | `SeekTo::frame` | `i64` | coordenada absoluta do packet onde o demuxer pousou |
   | `Demuxer::seek(track, frame)` | `i64` | alvo de coordenada absoluta |
   | `Decoder::set_preroll(until)` | `i64` | limite absoluto abaixo do qual a saída é descartada |
   | `SeekTo::preroll` | `u64` | duração local de preroll |
   | `Limits::max_frames` | `u64` | duração local máxima; nunca é comparada diretamente com PTS |
2. `Packet::pts` marca o começo do intervalo local `[offset, offset + frames)` relativamente
   a `Track::timeline_origin`. Para validar um packet, converter sua duração a coordenada
   assinada de forma checked, calcular `local_start = pts - timeline_origin` e
   `local_end = local_start + frames` com operações checked, exigir `local_start >= 0` e
   `local_end >= local_start`. Só quando `Track::padding > 0` o comprimento declarado é um
   limite final exato e se exige também `local_end <= Track::frames`; padding positivo com
   `Track::frames = None` é faixa inválida, pois não há fim contra o qual aplicar o trim.
   Com padding zero, um `Track::frames` conhecido é limite inferior conforme `DECODE-REQ-06`;
   packets posteriores ao declarado continuam válidos. Overflow, coordenada fora do intervalo representável ou
   intervalo incoerente resulta em erro tipado, nunca saturação.
3. Formatos sem origem temporal especial definem `timeline_origin = 0`; seus packets
   continuam com PTS locais não negativos e sua duração não muda. `Source::seek(u64)`
   continua sendo offset absoluto de bytes. `Chapter::start_frame` continua sendo índice
   local do container, sem trim. Nenhum desses dois valores é coordenada de apresentação.
4. **`Reader` trimado e lower-bound:** `Reader::frames()` devolve o comprimento trimado
   declarado quando conhecido, mas é exato apenas com `padding > 0`; sem padding, o valor
   declarado é limite inferior conforme `DECODE-REQ-06`, e a leitura prossegue até EOF.
   `Reader::seek(u64)` e `position()` permanecem locais e trimados. Após seek, a posição é o
   próximo PCM emitível na fronteira absoluta `SeekTo::frame + SeekTo::preroll`, convertida
   para índice local subtraindo `timeline_origin`, limitada por baixo a `delay` e depois
   ajustada para zero-based trimada. Esse é o próximo PCM emitível, não o início do packet
   pousado. `Demuxer::seek` pousa no packet anterior ou coincidente ao alvo solicitado;
   `SeekTo::preroll` é a distância local desse packet até o alvo alcançável, não uma garantia
   de que todo seek solicitado seja alcançável. Para alvo dentro do fluxo, a fronteira emitível
   corresponde ao alvo; se o alvo ultrapassar EOF, o demuxer retorna a posição final que de
   fato alcançou. O `Reader` só limita um seek além do fim declarado quando o comprimento é
   exato (`padding > 0`); com limite inferior ou duração desconhecida, não aplica limite final
   antes de EOF. Overflow em soma, conversão ou subtração retorna erro tipado; nunca saturação.
5. **Granule positions Ogg Opus:** `G_first` é o granule position da primeira página de áudio que completa packet; `D_first`, a soma das durações dos packets completos nela. Se a primeira página não é EOS, exige-se `G_first >= D_first` e a coordenada granule inicial antes dos samples dessa página é `G_initial = G_first - D_first`, conforme RFC 7845 §4.5. Se ela também é EOS, exige-se `G_first >= pre_skip`. Para `G_first < D_first`, §4.5 exige usar origem granule zero e trabalhar forward; o trim EOS de §4.4 retém `G_first` samples. Para `G_first > D_first`, §4.5 exige trabalhar backwards para inferir a coordenada granule inicial `G_initial = G_first - D_first` e a posição PCM inicial. §4.5 declara que ambas são maiores que zero neste ramo; §4.3 relaciona posição PCM e granule por `PCM = granule - pre-skip`. Assim, quando essa relação não produzir posição PCM positiva para o vetor, os metadados não satisfazem o ramo descrito pela RFC e devem ser rejeitados, não reinterpretados como posição inicial zero. A posição PCM corresponde à granule position menos `pre-skip`, segundo §§4.3 e 4.5.

   **Primeira página que completa packet e é EOS.** `G_first < D_first`: origem granule zero, mantém `G_first` samples e `padding = D_first - G_first`. `G_first == D_first`: mantém todos os samples e padding zero, resultado do cálculo EOS de §4.4 com granule anterior zero; a §4.5 não descreve esse ramo como regra separada. `G_first > D_first`: trabalha-se para trás e infere-se a origem granule `G_first - D_first`; mantém todos os `D_first` samples e padding zero; a posição PCM inicial inferida também deve ser positiva segundo §4.5, e sua relação com `G_initial` e `pre_skip` segue §4.3. `G_first < pre_skip` é inválido. Estas regras valem mesmo que páginas Ogg anteriores tenham carregado somente continuação e não completado packet algum: elas não fornecem granule anterior e não substituem a inferência para trás no ramo `>`. Os vetores golden fixam os três resultados e a conversão para posição PCM após pre-skip; igualdade é aplicação combinada das §§4.4–4.5 pelo projeto, não citação literal de ramo da RFC. Um vetor do ramo `>` cuja posição PCM inicial não seja positiva é rejeitado como inválido, pois não satisfaz §4.5.

   **EOS depois de uma página anterior que completou packet.** Seja `G_prev` o granule da página anterior mais recente que completou packet, `G_e` o granule EOS e `D_eos` a soma das durações dos packets completos na página EOS. O span mantido é `keep = G_e - G_prev`; exige-se arithmetic representável, `0 <= keep <= D_eos`, e `padding = D_eos - keep`. O perfil suportado exige ainda que o descarte não exceda a duração do último packet EOS, conforme a recomendação (SHOULD) da RFC 7845 §4.4. `Track::padding` é a duração local descartada; `Track::frames` é a soma bruta das durações locais de todos os packets. Padding nunca é inferido apenas do tamanho do último packet.
6. `timeline_origin = G_initial - pre_skip`, em aritmética signed checked; o PTS de cada
   packet é `timeline_origin + offset_local`, também checked. Assim a amostra audível
   inicial fica na coordenada `G_initial`, enquanto a API pública do `Reader` começa em
   zero. PTS negativo durante o pre-skip é válido; o índice local do packet não é negativo.
7. Seek Opus usa preroll mínimo de 3 840 samples (80 ms) quando há dados suficientes antes
   do alvo; se esse ponto recua antes do início PCM da stream, decodifica desde o começo e
   descarta até o alvo. Pre-skip inicial e preroll de seek são durações distintas. `Reader`
   mantém a saída trimada e não expõe PTS absoluto como `position()`.
8. A alteração de `Packet::pts`, `SeekTo::frame`, `Demuxer::seek` e
   `Decoder::set_preroll` é uma mudança da API pública. Todos os construtores e
   implementadores existentes são atualizados na mesma mudança da E01-13; origens dos
   formatos existentes são zero. Nenhum código muda antes da integração desta ADR e da
   spec do módulo.

## Alternativas consideradas

1. **Manter timestamps unsigned e rebater Opus para zero.** Rejeitada: perde a posição
   absoluta da stream, não representa PTS negativo após pre-skip e dificulta seek de
   segmentos recortados.
2. **Trocar todos os valores para um único tipo assinado.** Rejeitada: duração local pode
   exceder e não deve herdar a semântica de uma coordenada; `Reader` já tem contrato público
   trimado e local.
3. **Manter timestamps assinados absolutos e contagens locais não assinadas — escolhida.**
   Preserva as distinções dimensionais e permite validar os limites sem comparar PTS com
   duração.

## Consequências

### Positivas

- Coordenadas Ogg Opus podem ser negativas sem perder alinhamento absoluto.
- `Limits::max_frames`, trim, seek público e timestamp deixam explícita sua grandeza.
- Fórmulas de GP, pre-skip e EOS trim tornam-se testáveis com intermediários e bordas
  observáveis.
- Formatos atuais mantêm origem zero e a API pública do Reader mantém sua timeline.

### Negativas e riscos

- A alteração de API afeta todos os implementadores de `Demuxer`, `Decoder` e construtores
  de `Packet`/`Track`; todos precisam migrar juntos e receber testes de regressão.
- Streams com PTS absoluto extremo ou metadados de trim inconsistentes passam a falhar com
  erro tipado onde antes podiam saturar ou truncar silenciosamente.
- A interpretação do caso EOS `G_first == D_first` é a aplicação do projeto ao cálculo de §4.4,
  não um ramo explicitamente escrito na §4.5; o teste golden fixa essa aplicação.
- Exigir end trim EOS limitado ao último packet aplica como regra do perfil uma
  recomendação da RFC, o que pode rejeitar arquivo fora desse perfil mais estrito.

## Contratos relacionados

- [ADR-025 — Opus e demuxer Ogg compartilhado](ADR-025-opus-and-shared-ogg.md)
- [ADR-027 — decoder CELT próprio e escopo Opus da E01-13](ADR-027-opus-celt-proprio.md)
- [`vynamp-decode` — API pública e requisitos](../libs/decode/specs/decode.md)
- [`vynamp-decode` — critérios Opus/Ogg](../libs/decode/specs/formatos.md)
