# TASK-E01-13 CELT Vertical Slice Preparation and Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Preparar e, após as aprovações formais, implementar um vertical slice Opus CELT-only fullband próprio, sem dependências externas no produto, com oráculo reproduzível e encerramento por timebox.

**Architecture:** O demux Ogg compartilhado fornece pacotes Opus ao decoder CELT próprio em Rust/std. A fixture e a referência PCM são artefatos offline versionados e verificados por manifesto; o produto não usa libopus, FFI, processo auxiliar ou binding indireto.

**Tech Stack:** Rust/std, Cargo workspace do `vynamp-decode`, fixtures Ogg/Opus versionadas, PCM `f32` little-endian, manifesto SHA-256, toolchain pinada.

**Spec:** `libs/decode/tasks/items/TASK-E01-13.md`, `libs/decode/specs/decode.md`, `libs/decode/specs/formatos.md`, `.superpowers/e01-13-vertical-slice-design.md` e `.superpowers/e01-13-oracle-e-decision-tecnicas.md`.

## Global Constraints

- Decoder próprio em Rust, sem crates Opus/CELT externos, C/C++, FFI, processos auxiliares ou bindings indiretos.
- Aceitar somente CELT fullband; rejeitar NB, MB, WB e SWB nesta TASK.
- Fixtures: 48 kHz, mono e estéreo, 20 ms, 49 frames; pre-skip 312; end trim 648; 46.080 samples lógicos.
- PCM esperado `f32` little-endian; manifesto versionado contém parâmetros, ferramenta e hashes.
- Gerador com libopus permitido somente offline, fora do produto e da CI normal.
- Oráculo congelado antes do primeiro commit de implementação.
- SNR global e audível >= 90 dB; RMSE <= 3,16e-5; erro máximo <= 1e-4; correlação >= 0,999999; RMS por janela >= 1e-3; peak >= 0,05.
- Não iniciar implementação enquanto a spec/AC, fontes, fixture e claim não estiverem formalmente aprovadas.

## Review Focus

- **Timeline trimada:** `frames()` permanece bruto e a saída lógica aplica pre-skip/end trim; teste de contagem e duração.
- **Seek central:** seek no frame 25 de 49 retorna o slice esperado; teste compara posição e samples.
- **Largura de banda rejeitada:** NB/MB/WB/SWB falham explicitamente; teste por TOC.
- **Stereo/mono:** stereo não pode reutilizar silenciosamente o caminho mono; fixtures e teste separados.
- **Oráculo independente:** PCM de referência não pode ser produzido pelo decoder sob teste; manifesto e auditoria de origem.

---

### Task 0: Resolver contratos e claim antes da execução

**Files:**
- Modify: `libs/decode/tasks/items/TASK-E01-13.md` somente após aprovação formal do mantenedor.
- Modify: `libs/decode/specs/formatos.md` somente via PR de spec/ADR aprovado.
- Modify: `libs/decode/specs/decode.md` somente via aprovação da seção contratual.
- Create: `docs/superpowers/specs/` ou ADR oficial, conforme decisão de governança.

**Interfaces:**
- Consumes: decisões consolidadas nos dois documentos `.superpowers/`.
- Produces: AC aprovado, fonte de verdade sincronizada e uma claim única.

- [ ] Registrar a decisão do mantenedor aprovando ou rejeitando a mudança de AC-56 e a geometria do oráculo.
- [ ] Se houver mudança de contrato, abrir PR de spec/ADR separado; não editar a spec durante implementação.
- [ ] Inventariar as worktrees existentes de E01-13 e marcar uma única como canônica; as demais ficam arquivadas como referência.
- [ ] Conferir Issue, Project, branch e worktree; qualquer divergência bloqueia a execução.
- [ ] Registrar SHA-base de `origin/develop` e criar a claim canônica somente depois da reconciliação.

### Task 1: Fixar ambiente e baseline

**Files:**
- Create/Modify: manifesto de toolchain somente se já houver convenção oficial.
- Test: nenhuma alteração de produto.

**Interfaces:**
- Consumes: claim canônica e SHA-base aprovados.
- Produces: baseline assinado pelo checador.

- [ ] Executar `cargo xtask doctor` e registrar resultado.
- [ ] Fixar a toolchain aprovada e registrar OS/comandos.
- [ ] O checador executar fmt, clippy e testes do módulo antes de qualquer implementação.
- [ ] Preservar o resultado e não alterar código para fazer baseline passar.

### Task 2: Gerar e congelar o oráculo offline

**Files:**
- Create: `crates/vynamp-decode/tests/fixtures/opus/opus-celt-fb-mo-48k-20ms.opus`.
- Create: `crates/vynamp-decode/tests/fixtures/opus/opus-celt-fb-st-48k-20ms.opus`.
- Create: referências PCM `f32` little-endian.
- Create: manifesto versionado com parâmetros, versão/hash da ferramenta e SHA-256.

**Interfaces:**
- Consumes: ferramenta offline autorizada e AC congelado.
- Produces: fixtures e PCM imutáveis para os testes.

- [ ] Registrar versão, origem e SHA-256 do binário libopus usado offline.
- [ ] Gerar exatamente 49 frames de 20 ms, com pre-skip 312 e end trim 648.
- [ ] Verificar que a duração lógica é 46.080 samples e que não há janela final parcial.
- [ ] Calcular SHA-256 de cada artefato e preencher o manifesto.
- [ ] Repetir a geração em ambiente limpo e verificar hashes idênticos.

### Task 3: Implementar por fases TDD

**Files:**
- Modify: arquivos do crate proprietário identificados pelo implementador após o contrato.
- Test: `crates/vynamp-decode/tests/opus_celt.rs`.
- Create: evidências em `evidence/PR/TASK-E01-13/`.

**Interfaces:**
- Consumes: fixtures, manifesto, demux Ogg compartilhado e baseline.
- Produces: decoder CELT próprio e API de frames/seek/timeline.

- [ ] Fase 1: demux/metadados; escrever teste vermelho e implementar somente o necessário.
- [ ] Fase 2: núcleo de síntese CELT; cobrir bitstream, bandas e overlap-add.
- [ ] Fase 3: stereo e rejeição explícita das larguras não-FB.
- [ ] Fase 4: pre-skip, end trim, `frames()`, timeline e seek central.
- [ ] Fase 5: integração, métricas, auditoria de proveniência e evidências.
- [ ] Cada fase termina com teste, artefatos estáveis e parecer do implementador e checador.

### Task 4: Gates e encerramento

- [ ] Executar duas rodadas limpas de fmt, clippy, testes, métricas e auditoria de dependências.
- [ ] Confirmar hashes estáveis e ausência de artefatos/dependências proibidos.
- [ ] Revisor independente auditar diff, proveniência e critérios.
- [ ] Se falhar, anexar comando, teste mínimo, artefatos/hashes e causa; não reduzir o critério.
- [ ] Encerrar como entregue somente com pacote completo; caso contrário aplicar Bloqueada/Cancelada conforme a causa, sem retomada automática.

## Blockers discovered before execution

- `libs/decode/tasks/items/TASK-E01-13.md` ainda diz que `DECODE-AC-56` é “autorado, não aprovado”.
- `libs/decode/specs/decode.md` declara que as seções contratuais relevantes não estão aprovadas.
- Há múltiplas worktrees e branches históricas de E01-13; nenhuma pode ser escolhida como canônica sem reconciliação da claim.
- O manifesto e os hashes não existem enquanto as fixtures não forem geradas; isso é saída da Task 2, não dado que possa ser inventado no planejamento.
