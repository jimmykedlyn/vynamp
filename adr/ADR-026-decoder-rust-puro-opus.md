# ADR-026 — proposta de decoder Rust puro para Opus CELT (rejeitada)

- **Status:** Encerrada — proposta rejeitada pelo mantenedor em 2026-12-09; não integrada
- **Data:** 2026-12-01
- **Decisor:** jimmykedlyn

> Registro histórico de uma proposta rejeitada. Nenhuma dependência, licença, versão ou
> perfil descrito abaixo está autorizado. A decisão vigente proposta para a E01-13 está
> em [ADR-027](ADR-027-opus-celt-proprio.md); a timeline está em
> [ADR-028](ADR-028-timeline-decode-assinada.md). O corpo abaixo foi preservado para
> documentar a alternativa considerada, não constitui decisão aceita.

## Contexto

A [TASK-E01-13](../libs/decode/tasks/items/TASK-E01-13.md) entrega um adapter para Opus CELT-only fullband em `vynamp-decode`. A [ADR-011](ADR-011-pilha-propria.md) estabelece a pilha de áudio própria e exclui dependências de terceiros do caminho de reprodução. A [ADR-025](ADR-025-opus-and-shared-ogg.md) já fixa a separação entre o demuxer Ogg e o decoder: o demuxer preserva `OpusHead` e `OpusTags` em `Track::codec_private`, e o adapter consome `Track` e `Packet`, sem analisar páginas Ogg.

O design aprovado para a TASK-E01-13 seleciona `opus-decoder` 0.1.1, crate Rust pura, decoder-only, declarada sob MIT OR Apache-2.0, MSRV 1.85 e sem `unsafe`, FFI ou C. A dependência de runtime declarada por ela é `thiserror` 2.0.18, também MIT OR Apache-2.0. Esta ADR propõe a exceção nominal e estritamente delimitada à ADR-011; não altera a política geral para outros componentes nem afirma que a árvore de dependências ou o inventário já foram auditados.

## Decisão proposta

1. Emendar a [ADR-011](ADR-011-pilha-propria.md) para autorizar exclusivamente `opus-decoder = 0.1.1` no adapter Opus da `vynamp-decode` da TASK-E01-13. A declaração e a resolução devem fixar a versão exata, com o `Cargo.lock` do módulo versionado. Nenhuma outra versão, atualização transitiva ou uso em outro módulo fica autorizado por esta exceção.
2. Limitar o suporte anunciado pelo adapter a Opus CELT-only fullband a 48 kHz, mono ou estéreo, mapping family 0 e configurações TOC 28–31. Validar os cabeçalhos e o perfil antes de decodificar; devolver `Unsupported` para SILK, modo híbrido, multistream, mapping family diferente de 0, ganho `output_gain` não-zero e qualquer perfil fora desses limites. A dependência não amplia a capability anunciada pelo Vynamp.
3. Manter o parsing estrutural de Ogg exclusivamente em `vynamp-decode-ogg`, conforme a ADR-025. O adapter recebe `Track`/`Packet` e os cabeçalhos de codec já preservados; não implementa páginas, lacing, CRC, montagem de pacotes, granules nem seek do container.
4. Manter FFmpeg somente como oráculo independente de desenvolvimento e de fixtures; nunca como dependência de build ou runtime.
5. Preservar a fronteira da ADR-011 fora desta exceção: nenhuma outra dependência de terceiros é autorizada no caminho de reprodução por esta ADR. `thiserror` 2.0.18 é identificado como dependência transitiva de runtime da versão autorizada, não como autorização para adicioná-lo diretamente ou atualizar sua versão sem evidência da resolução real.
6. Antes de integrar a implementação da TASK-E01-13, auditar e anexar evidência para o `Cargo.lock` do módulo, a árvore efetiva de dependências de runtime e as licenças/metadados de todos os nós introduzidos. Confirmar que `opus-decoder` resolve para 0.1.1, que `thiserror` resolve para 2.0.18 e que a árvore não contém dependências inesperadas, nativas, C ou FFI. Atualizar o inventário de licenças e os notices/SBOM exigidos usando os dados efetivamente resolvidos. O `Cargo.lock` do umbrella não representa a árvore do submódulo e não substitui essa auditoria.
7. Esta ADR não redefine trim, pre-skip, end padding ou a timeline de `Reader`; esses contratos continuam com as TASKs e decisões já donas, em particular a TASK-E17-02. Rejeitar ganho não-zero é limite de suporte do adapter, não uma política geral de ganho/DRC.

## Alternativas consideradas

1. **`opus-decoder` 0.1.1 — selecionada na proposta.** Decoder-only, Rust pura, licença declarada MIT OR Apache-2.0, MSRV 1.85 e sem `unsafe`, FFI ou C, segundo o design aprovado. Sua superfície corresponde ao uso CELT-only solicitado e evita incorporar caminho de encoder. O custo é abrir uma exceção de terceiro no runtime de reprodução e manter auditoria por versão, árvore e licença.
2. **`rusty-opus` 1.2.1.** A investigação preliminar descrita no design o identifica como Rust puro e sem dependências, mas a crate inclui encoder, além do decoder necessário. Isso amplia a superfície não usada; sua licença e API também teriam de ser auditadas antes de qualquer adoção. Não selecionada para esta TASK.
3. **Fork, vendoring ou decoder próprio.** Dariam controle sobre o código e a integração, mas transfeririam ao projeto a manutenção do fork ou a implementação completa, incluindo revisão de segurança, proveniência/licença e conformidade do codec. Não eliminariam o trabalho de validar o perfil. Não selecionados para o escopo da TASK-E01-13.
4. **FFI para uma implementação nativa.** Rejeitada para esta entrega: introduziria a fronteira FFI e código nativo/C, incompatíveis com as propriedades aprovadas para a dependência escolhida; acrescentaria requisitos de build, linkagem e distribuição por plataforma, além de auditoria própria da implementação e licença. Não é autorizada como fallback implícito.

## Consequências

### Positivas

- A TASK-E01-13 pode implementar o perfil CELT-only sem promover FFmpeg a runtime nem duplicar o demuxer Ogg.
- A exceção à pilha própria fica nominal, presa a uma versão, módulo e perfil verificáveis; os demais codecs, módulos e versões continuam sob a regra geral da ADR-011.
- A validação explícita de cabeçalho e perfil impede que a implementação interna de outros modos da dependência seja confundida com suporte oferecido pelo Vynamp.

### Negativas e obrigações

- Há duas crates externas no caminho de runtime do módulo para esta exceção: `opus-decoder` e sua dependência declarada `thiserror`. A licença permissiva declarada não substitui a auditoria dos metadados, da árvore resolvida, do `Cargo.lock` e das obrigações de notices/SBOM.
- O projeto passa a acompanhar uma dependência upstream em uma área sensível de áudio. A versão não pode ser atualizada silenciosamente; mudança de versão ou da árvore exige nova revisão da autorização e evidência.
- O perfil suportado é intencionalmente menor que as capacidades internas possíveis do decoder; SILK, híbrido, multistream, mapping adicional e ganho não-zero devem permanecer rejeitados, mesmo que a biblioteca consiga processá-los.
- A auditoria pendente deve ocorrer no repositório do módulo durante a implementação: o submódulo não está incluído como workspace nem sua árvore é representada pelo `Cargo.lock` do umbrella. O inventário `delivery/05-inventario-licencas.md` só deve ser alterado depois de medir versões e licenças efetivamente resolvidas; esta proposta não registra contagens nem afirmações de auditoria não executadas.

## Contratos relacionados

- [ADR-011 — pilha de áudio própria](ADR-011-pilha-propria.md)
- [ADR-025 — Opus e demuxer Ogg compartilhado](ADR-025-opus-and-shared-ogg.md)
- [`TASK-E01-13` — Opus CELT-only fullband](../libs/decode/tasks/items/TASK-E01-13.md)
- [`TASK-E01-14` — Opus SILK e híbrido](../libs/decode/tasks/items/TASK-E01-14.md)
- [`TASK-E17-02` — trim, ganho e timeline por codec](../libs/decode/tasks/items/TASK-E17-02.md)
