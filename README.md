# VODKA GTX 1660 (DXR Tier 1.0 Lighting Fix)

An independent standalone repository based on **VODKA 0.7.0** ([skuza-oss/vodka](https://github.com/skuza-oss/vodka)) and **larp** ([larpcity/larp](https://github.com/larpcity/larp)), patched to fix pitch-black indirect lighting and `0x80070057` ray-query shader refusals on **NVIDIA GTX 1660 / 1650 / 10-series** GPUs (DXR Tier 1.0, without hardware Tier 1.1 inline ray queries).

Licensed under **GNU GPL-3.0-or-later** ([LICENSE](LICENSE)).

> **Disclaimer:** This repository and its release ZIP contain **no original game files, game code, game assets, saves, caches, or proprietary SDK binaries**. Supply your own copy of the Xbox Series title. This project is independent of the game's developer and publisher.

---

## Startup diagnostics / Diagnóstico da inicialização

**EN** Extract the entire Windows package. Open PowerShell in its folder. If an older package lacks `-Diagnostics`, use [the updated launcher script](scripts/launch-gtx1660.ps1) beside `vodka.exe`. Paste the path to the folder containing `game_scarlett_master.exe` when prompted.

**PT-BR** Extraia o pacote completo do Windows e abra o PowerShell na pasta extraída. Se a versão antiga não reconhecer `-Diagnostics`, coloque [o script atualizado](scripts/launch-gtx1660.ps1) ao lado do `vodka.exe`. Quando solicitado, cole a pasta que contém o arquivo `game_scarlett_master.exe`.

```powershell
$game = (Read-Host 'Game folder / Pasta do jogo').Trim('"')
.\launch-gtx1660.ps1 -GameDir $game -Diagnostics
```

**EN** A separate folder under `%LOCALAPPDATA%\VODKA\logs` stores stdout, stderr, the exit code and the location of the game's crash logs. Look before the first `BacktraceBreakpad` message. Remove private paths, identifiers and upload URLs from any excerpts. Do not post dumps.

**PT-BR** Cada execução cria uma pasta em `%LOCALAPPDATA%\VODKA\logs` com as saídas, o código de saída e a localização dos registros de falha. Procure o erro antes da primeira mensagem `BacktraceBreakpad`. Remova caminhos pessoais, identificadores e URLs de envio dos trechos que compartilhar. Não publique arquivos de despejo de memória.

## Native 8.6 — Outdoor shadows / Sombras externas

**EN**

**Outdoor shadows under trees.** When most of a street is shaded, the old filter could treat the shadows as normal lighting. VODKA now looks for sunlight scattered across foliage at several points in the scene. It lifts shadow detail on nearby vehicles, boat hulls and pavement, then fades the correction with distance. It uses the existing HDR pass before upscaling.

The 8.5 copy queue recovery remains in place. Resolution, textures, XeSS and frame generation settings are unchanged. Extract the complete ZIP and keep your existing profile and saves.

**Verification.** 618 automated tests and seven separate hardware tests passed on a GTX 1660. In synthetic scenes, scattered sunlight triggered the correction. A concentrated patch, distant background and handheld screen did not. The appearance of the original street and in-game FPS still need confirmation.

**PT-BR**

**Sombras externas sob árvores.** Quando quase toda a rua estava na sombra, o filtro podia interpretar as áreas escuras como iluminação normal. Agora o VODKA identifica pontos de sol espalhados pela vegetação. O ajuste recupera detalhes em veículos próximos, cascos de barcos e no chão. A intensidade diminui com a distância. O cálculo usa a etapa HDR que já existia antes da ampliação da imagem.

A recuperação da fila de cópias da 8.5 continua ativa. A atualização preserva a resolução, as texturas, o XeSS e a geração de quadros. Extraia o ZIP completo e mantenha seu perfil e seus saves.

**Verificação.** Passaram 618 testes automáticos e sete testes separados numa GTX 1660. Em cenas simuladas, a luz espalhada ativou o ajuste. Uma mancha de luz concentrada, o fundo distante e a tela do celular não ativaram o efeito. A aparência da rua original e o FPS ainda precisam de confirmação em partida.

## Native 8.5 — Copy queue recovery / Recuperação da fila de cópias

**EN**

This build addresses a crash while recording Direct3D 12 uploads (0x8007000E). VODKA now splits long copy lists after resolving overlapping writes. If recording runs out of memory, it discards the failed list, releases unused command storage and retries only the unsent range with a smaller batch. Work already submitted to the GPU keeps its original order.

The retry limit prevents an endless loop. If memory remains exhausted or the device is lost, VODKA still stops and records the error. The update keeps the existing resolution, texture settings and XeSS options. No FPS increase is claimed.

**PT-BR**

Esta versão trata o fechamento por falta de memória ao gravar comandos de cópia no Direct3D 12 (0x8007000E). O VODKA divide listas longas depois de resolver gravações sobrepostas. Se faltar memória, ele descarta a lista que falhou, libera espaço de comandos ociosos e tenta novamente em lotes menores. Só o trecho pendente é reenviado. A GPU mantém a ordem dos comandos já recebidos.

O número de tentativas é limitado. Se continuar faltando memória ou o dispositivo parar de responder, o VODKA encerra e registra a falha. A atualização mantém a resolução, as texturas e as opções do XeSS. O desempenho no jogo ainda precisa ser medido.

## Native Test 8.4 — Canopy shadows and texture fallback / Sombras sob árvores e recuperação de texturas

### English

The 8.3 shadow correction needed a visible horizon. This test also checks for shaded and sunlit surfaces a few metres away, so a downward view or a tree canopy can still trigger it. It lifts deep shadows, limits extreme foreground brightness in those scenes and reduces glare through bright windows. It keeps the XeSS Quality and 2× frame generation settings.

If a 2D texture read fails before a complete image is available, VODKA now looks in its texture cache for a complete copy with matching identity and format. It can use a coarser level until a valid detailed read arrives. The optional lighting log counts these events under `cached_fallbacks`. The original read error remains visible. If the cache is empty and the archive contains missing data, the game files still need integrity verification.

Extract the complete ZIP in a separate folder. Keep the existing profile and saves. Check the same shaded street and balcony door in daylight. In-game performance and the appearance of individual scenes still need confirmation.

### Português do Brasil

A correção de sombras da 8.3 dependia de um horizonte visível. A 8.4 também procura superfícies ao sol e à sombra a alguns metros da câmera. Assim, o ajuste pode funcionar sob árvores ou com a câmera apontada para o chão. Ele recupera detalhes escuros, limita o excesso de brilho em primeiro plano nessas cenas e reduz o clarão nas janelas. Mantém XeSS Qualidade e geração de quadros 2×.

Se uma leitura de textura 2D falhar antes de haver uma imagem completa, o VODKA procura no cache uma cópia completa da mesma textura e do mesmo formato. Pode usar um nível de detalhe menor até receber dados válidos em alta resolução. O contador `cached_fallbacks` do registro opcional de iluminação mostra quantas vezes isso aconteceu. O erro de leitura continua visível. Se faltarem dados no arquivo e no cache, ainda será preciso verificar a integridade da instalação.

Extraia o ZIP completo em outra pasta. Preserve seu perfil e seus saves. Compare a mesma rua à sombra e a porta da varanda durante o dia. O desempenho e a aparência das cenas ainda precisam de confirmação no jogo.

## Native Test 8.3 — Outdoor shadows / Sombras externas

### English

This test aims to bring back detail on shaded vehicles and nearby roads in daylight. The renderer preserves some indirect light under strong occlusion. It checks the current horizon, overhead cover and sunlit surfaces to distinguish open views from bright windows. The shadow adjustment reuses the existing HDR pass and fades out on distant scenery and close handheld screens.

**Updating from 8.2** — Extract the complete ZIP into a separate folder and keep your profile and saves. The preset keeps XeSS Quality, XeSS 2× frame generation, full texture detail with adaptive memory limits and the 8.1 lighting shader. Compare the same parked vehicle in shade and sunlight. Check the horizon and the view back through a doorway. This change cannot restore missing texture data. In-game results and frame times still need confirmation.

### Português do Brasil

Esta versão de teste procura recuperar detalhes de veículos e do chão próximo em áreas de sombra durante o dia. O renderizador preserva parte da luz indireta onde há muita oclusão. Ele usa o horizonte, a cobertura acima da câmera e as superfícies ao sol para distinguir áreas abertas de janelas claras. O ajuste aproveita a etapa de HDR existente e perde força à distância e bem perto da câmera, como na tela do celular.

**Para atualizar da 8.2**, extraia o ZIP inteiro em outra pasta e preserve o perfil e os saves. O perfil mantém XeSS Qualidade, geração de quadros XeSS 2×, texturas completas com limites adaptativos de memória e o shader de iluminação da 8.1. Compare o mesmo veículo à sombra e ao sol. Confira também o horizonte e a vista de dentro de casa. Esse ajuste não recupera dados de textura ausentes. A imagem e o desempenho no jogo ainda precisam de confirmação.

## Native Test 8.2 — Texture streaming / Carregamento de texturas

### English

This test targets road surfaces and other streamed textures that stay blurry after a partial upload. The loader now rebuilds missing detail levels and array slices from a complete 2D read, even when the old texture starts at the expected level. It reuses the bytes already read. Credit to [Htaie and the VODKA contributors, #4020](https://github.com/skuza-oss/vodka/pull/4020).

**Updating from 8.1** — Extract the complete ZIP into a separate folder. Keep your saves and profile. To match the new preset, use `texture_detail = full` and `max_tex_upgrades_per_frame = 5` in your active settings file. The old preset allowed two upgrades per frame. Full detail can increase memory usage. The adaptive limits, 8.1 lighting shader, XeSS Quality and XeSS 2× frame generation remain in place.

**Testing** — Start with the normal launcher. If a road stays flat when standing still, compare the same spot with `-DirectLists` added to the PowerShell command. This experimental option can reduce FPS. See [VODKA #2004](https://github.com/skuza-oss/vodka/issues/2004). With `-LightingLog`, the local log includes periodic texture pressure, requested detail reductions and cumulative partial upload and recovery counts. These counts cannot identify a specific road.

### Português do Brasil

Esta versão de teste trata texturas que continuam borradas depois de um carregamento parcial. Quando recebe uma leitura 2D completa, o VODKA recupera os níveis de detalhe e as camadas que faltavam, mesmo se a textura anterior começar no nível esperado. Ele reutiliza os dados já lidos. Créditos a [Htaie e aos colaboradores do VODKA, #4020](https://github.com/skuza-oss/vodka/pull/4020).

**Para atualizar da versão 8.1**, extraia o ZIP completo em uma pasta separada. Preserve os saves e o perfil. Para usar o novo ajuste, defina `texture_detail = full` e `max_tex_upgrades_per_frame = 5` no arquivo de configurações ativo. O perfil anterior permitia duas atualizações por quadro. Texturas completas podem consumir mais memória. Os limites adaptativos, o shader de iluminação da 8.1, o XeSS Qualidade e a geração XeSS 2× continuam ativos.

**Teste primeiro pelo iniciador normal.** Se a rua continuar lisa mesmo com o personagem parado, compare a mesma cena acrescentando `-DirectLists` ao comando do PowerShell. Essa opção experimental pode reduzir o FPS. Veja o [relato no VODKA #2004](https://github.com/skuza-oss/vodka/issues/2004). Com `-LightingLog`, o registro local mostra a pressão de memória, as reduções de detalhe solicitadas e os totais de carregamentos parciais e recuperações. Esses totais não identificam uma rua específica.

## Native Test 8.1 — Indoor lighting / Iluminação interna

### English

This test targets white speckles around windows, doors and bedding on GTX cards without inline ray queries. It restores the neutral Primary Gather shader adapted from [KevinVenancio's AURA #55](https://github.com/nogueiraaaabb/aura/pull/55). Empty probes now clear stale depth and mark the surface as missing. Test 8 texture recovery stays in place. The CPU scene grid and extra sunlight calculations from Test 7 stay disabled.

**Updating from Test 8** — Install the complete ZIP, including `shader-replace`. The executable still reports `native.8-portable`. Keep your existing profile. To match the new preset, select **F10 → Untested → Global illumination quality → medium** and turn **Ray Reconstruction** off. Medium can increase GPU load. The preset keeps XeSS Quality and XeSS frame generation at 2×.

**Validation** — The GTX 1660 passed a synthetic Direct3D 12 test of the packed records, depth borders and adjacent probes. The visual result and frame rate still need an in-game comparison.

### Português do Brasil

Esta versão de teste trata os pontos brancos na cama e nas bordas de portas e janelas em placas GTX sem consultas de raios em linha. O shader Primary Gather, adaptado da [correção de KevinVenancio no AURA #55](https://github.com/nogueiraaaabb/aura/pull/55), limpa a profundidade antiga e marca as amostras sem superfície válida. A recuperação de texturas da versão 8 continua ativa. A grade de cena na CPU e os cálculos extras de luz solar da versão 7 continuam desativados.

**Para atualizar da versão 8**, instale o ZIP completo com a pasta `shader-replace`. O executável continua identificado como `native.8-portable`. Preserve seu perfil. Para aplicar o novo ajuste, selecione **F10 → Untested → Global illumination quality → medium** e desligue **Ray Reconstruction**. O nível Médio pode aumentar o uso da GPU. O perfil mantém XeSS Qualidade e geração de quadros XeSS em 2×.

**Validação** — A GTX 1660 passou no teste simulado do Direct3D 12 com os dados de superfície, as bordas de profundidade e as amostras vizinhas. Ainda falta conferir a imagem e medir o FPS no jogo.

## Native Test 8 — Texture recovery / Recuperação de texturas

### English

**Native Test 8** addresses the slowdown and dark outdoor lighting reported in Test 7 on the GTX 1660. It restores the complete Test 6 lighting path, including both matching Tier 1.0 shaders. The CPU scene grid, the extra solar ray march and the close-range daylight cutoff from Test 7 are removed. The phone brightness adjustment stays in place.

- A failed 2D texture upgrade can leave a gap in the next request. The loader now requests those missing levels when the current texture is a safe source. It keeps the previous complete image until every required slice is ready.
- Nearby detail can recover after the streaming budget shrinks. This requires an uninterrupted interval without refused requests, enough pool space and VRAM within target. Existing safeguards still apply under load.
- Texture compaction avoids repeating a scan that freed nothing for up to three frames. A pressure change or a significant occupancy change brings the next check forward.
- The expanded F9 panel shows `Mip drop N/M/F` when the engine controls texture streaming. `P2/4  0/1/1` means pressure level 2 of 4, requesting zero detail levels removed nearby and one removed at medium and far distances. It describes requests, not measured residency.

**Updating from Test 7** requires the complete ZIP, including `shader-replace`. Extract to a separate folder and keep your saves, cache and existing graphics settings. The render resolution, texture preset and XeSS frame generation settings are unchanged. Game files and vendor runtimes are separate.

The texture recovery regression was reproduced offline. Synthetic D3D12 tests on a GTX 1660 cover textures and lighting. Gameplay, sustained FPS and the appearance of individual scenes remain unverified. Test 6 lighting can still show bright areas near some windows.

### Português do Brasil

O **Native Test 8** trata da lentidão e do escurecimento em áreas externas relatados no Teste 7 na GTX 1660. A iluminação volta ao conjunto completo do Teste 6, incluindo os dois shaders Tier 1.0 correspondentes. Saem a grade calculada na CPU, a etapa adicional de rastreamento do sol e o corte da luz externa perto da câmera. O ajuste de brilho do celular foi mantido.

- Quando uma falha de alocação deixa uma textura 2D incompleta, o motor volta a pedir os níveis que faltam se a textura atual puder ser reaproveitada. A imagem anterior fica visível até que todas as partes necessárias estejam prontas.
- O detalhe próximo pode voltar após a redução do orçamento de texturas. É preciso passar um intervalo sem recusas, ter folga na memória de texturas e estar dentro da meta de VRAM. As proteções continuam ativas sob carga.
- Quando uma varredura não libera memória, o motor pode esperar até três quadros antes de repetir o trabalho. Mudanças de pressão ou de ocupação relevante antecipam a verificação.
- O painel completo do F9 exibe `Mip drop N/M/F` quando o motor controla o carregamento das texturas. Por exemplo, `P2/4  0/1/1` indica pressão 2 de 4 e pedidos com detalhe completo de perto e um nível a menos nas distâncias média e longa. O painel mostra o que foi pedido. O carregamento ainda pode estar em andamento.

**Para atualizar do Teste 7**, extraia o ZIP completo em uma pasta separada, incluindo `shader-replace`. Preserve os saves, o cache e as configurações atuais. A resolução, o perfil de texturas e a geração de quadros XeSS permanecem iguais. O jogo e as bibliotecas dos fabricantes são fornecidos à parte.

A falha de recuperação de detalhe foi reproduzida em teste. Os testes sintéticos em Direct3D 12 na GTX 1660 cobrem texturas e iluminação. O visual das cenas e o FPS em partida ainda precisam de validação. A iluminação do Teste 6 ainda pode deixar áreas claras perto de algumas janelas.

## Native Test 7 — Superseded / Substituído

The experimental lighting in Test 7 was reverted in Test 8. A iluminação experimental do Teste 7 foi revertida no Teste 8.

**Credits / Créditos** — Selected GPL engine changes adapted from [AURA v1.1.2](https://github.com/nogueiraaaabb/aura/tree/v1.1.2) by nogueira and contributors, including Darner lighting and [KevinVenancio’s Primary Gather fix](https://github.com/nogueiraaaabb/aura/pull/55).

## Native Test 6 — Indoor lighting / Iluminação em interiores

## English

**Native Test 6** addresses the blue cast and bright streaks reported on indoor floors and skin in Test 5.

- Restore 11 lighting and shadow passes on both direct and indirect dispatches. Even when a ray misses, the GTX shaders still write data needed by later passes.
- Initialize the light history on the first frame and discard stale brightness after a sharp drop in scene lighting. The checkerboard variant now targets its own diffuse light buffer.
- Keep the phone display adjustment, texture recovery, VRAM settings and XeSS support from Test 5. The render resolution and texture settings are unchanged.

The new daylight-to-interior regression test failed on Test 5 and passed on a GTX 1660 with Test 6. This was a synthetic D3D12 test. In-game appearance and FPS remain unverified. Restoring the passes can increase GPU work.

Extract the full ZIP to a separate folder and keep your existing settings and saves. If updating a complete Native Test 5 installation, only `vodka.exe` needs to change. No cache deletion is required. The game and vendor runtimes are separate.

## Português do Brasil

O **Native Test 6** trata do tom azulado na pele e das faixas brancas no piso relatadas em interiores no Teste 5.

- Restaura 11 etapas de iluminação e sombra. Mesmo quando o raio não atinge uma superfície, os shaders da GTX ainda gravam dados necessários para as etapas seguintes.
- Inicializa o histórico de luz no primeiro quadro e descarta o excesso de brilho anterior quando a iluminação cai bruscamente. Corrige também a seleção da saída de luz difusa no modo quadriculado.
- Mantém o ajuste do celular, a recuperação de texturas, os ajustes de VRAM e o suporte ao XeSS do Teste 5. A resolução de renderização e as configurações de textura permanecem iguais.

O novo teste de transição da luz do dia para um ambiente fechado falhou no Teste 5 e passou no Teste 6 em uma GTX 1660. Foi um teste simulado em Direct3D 12. A imagem e o FPS em partida ainda precisam de confirmação. Restaurar as etapas pode aumentar o trabalho da GPU.

Extraia o ZIP completo em uma pasta separada e mantenha seus ajustes e saves. Se já instalou o Native Test 5 completo, basta substituir `vodka.exe`. Pode manter o cache. O jogo e as bibliotecas dos fabricantes são fornecidos separadamente.

## Native Test 5 — Phone, lighting and VRAM / Celular, iluminação e VRAM

## English

**GTX 1660 test build 5** keeps the custom VODKA 0.7.0 renderer. It backports selected texture and memory changes from [VODKA 0.7.7](https://github.com/skuza-oss/vodka/releases/tag/v0.7.7) and adapts the phone, probe and shadow work from [thedanmaor's proposed GTX patch](https://github.com/skuza-oss/vodka/pull/3805) and larp 50fdc69.

- Suppress sky leakage from empty ray queries, order material tile writes and use integer shadow tile lists. Limit broad glare on indoor surfaces while protecting close white lettering.
- Adjust emission on the identified phone shader on NVIDIA without DXR 1.1. The default is nine stops. Set `LARP_PHONE_GLOW=0` to disable or choose 1–12. This fixed adjustment may look bright at night.
- Keep the last complete texture through partial or failed updates. Correct volume slice layout and release unused GPU allocations sooner when over budget. No reduction in render scale or texture settings.

Install the entire ZIP in a separate folder, including the shader replacements. Keep existing saves, settings and caches. Translation will refresh once. The game and vendor runtimes are separate. XeSS frame generation needs XeSS and XeLL. Offline tests cover the local phone shader, synthetic HDR scenes and texture recovery on a GTX 1660. Gameplay, the sky at the doorway and sustained FPS still need confirmation.

## Português do Brasil

**GTX 1660 teste 5** mantém o renderizador personalizado do VODKA 0.7.0. A versão incorpora ajustes de texturas e memória do [VODKA 0.7.7](https://github.com/skuza-oss/vodka/releases/tag/v0.7.7) e adapta o trabalho de [thedanmaor para a série GTX](https://github.com/skuza-oss/vodka/pull/3805) e do larp 50fdc69.

- Reduz a luz do céu que entrava em interiores por consultas sem resultado, sincroniza a iluminação dos materiais e corrige a leitura das sombras. Limita reflexos largos e preserva letras brancas próximas da câmera.
- Ajusta o brilho do material identificado no celular em placas NVIDIA sem DXR 1.1. O valor padrão é 9. Use `LARP_PHONE_GLOW=0` para desligar ou escolha de 1 a 12. O ajuste é fixo e pode ficar forte à noite.
- Mantém a última textura completa quando a próxima chega incompleta ou falha. Corrige a posição das camadas de texturas 3D e libera memória de vídeo ociosa mais cedo quando o uso ultrapassa o orçamento. Preserva as configurações de resolução e texturas.

Extraia o ZIP completo em uma pasta separada, incluindo os shaders. Mantenha os saves, as configurações e o cache. A tradução será renovada uma vez. O jogo e as bibliotecas dos fabricantes são fornecidos separadamente. A geração de quadros XeSS precisa de XeSS e XeLL. Testes sem abrir o jogo cobriram o shader do celular, cenas HDR simuladas e recuperação de texturas na GTX 1660. A imagem na partida, a faixa no céu vista da porta e o FPS sustentado ainda precisam de confirmação.

## Native Test 4 — Indoor transitions / Transições para interiores

**EN** Entering a closed room could carry 94% of the previous outdoor lighting weight into the next frame. The lighting history now follows the visible sky near enclosure. This limits stale light in reflections, diffuse lighting and late fog. The HDR filter also protects small saturated details before testing for isolated white pixels. Both failures were reproduced with synthetic GPU inputs. In-game scenes and sustained FPS remain unverified.

**PT-BR** Ao entrar em um cômodo fechado, o quadro seguinte podia manter 94% do peso da iluminação externa. Agora o histórico acompanha a porção de céu visível na transição. Isso limita a luz residual nos reflexos, na iluminação difusa e na névoa. O filtro HDR protege detalhes de cor intensa antes de procurar pontos brancos isolados. As duas falhas foram reproduzidas com cenas sintéticas na GPU. A comparação dentro do jogo e a estabilidade de FPS em sessões longas continuam pendentes.

## Native Test 3 — Reflections and texture detail / Reflexos e texturas

**EN** The filter checks a wider area on the same surface for bright patches on fabric. It reduces short bright streaks on shaded floors and glare through cool-tinted glass before upscaling. It leaves the original game archives untouched.

For XeSS Quality with 2x frame generation, select XeSS, Quality and XeSS 2x in your profile. The launcher also accepts `LARP_XESS_FG=2`. Use `-FullTextures` to request the original texture detail for one run. Adaptive streaming can still reduce detail under memory pressure. This option can increase VRAM use and cause stuttering on cards with little headroom.

**PT-BR** O filtro verifica uma área maior da mesma superfície ao procurar manchas claras no tecido. Ele reduz faixas de brilho em pisos na sombra e o clarão de vidros azulados antes de ampliar a imagem. Os arquivos originais do jogo ficam intactos.

Para usar XeSS Quality com geração de quadros 2x, selecione XeSS, Quality e XeSS 2x no perfil. O iniciador também aceita `LARP_XESS_FG=2`. Use `-FullTextures` para pedir o detalhe original das texturas por uma sessão. O carregamento adaptativo ainda pode reduzir o detalhe quando a memória estiver cheia. A opção pode aumentar o uso de VRAM e causar travamentos breves em placas com pouca memória livre.

## Native Test 2 — Indoor lighting / Iluminação interna

**EN** This build reads smaller bright openings and lifts nearby backlit shadows. It limits excess light from late fog passes and treats nearby reflection spikes under an awning separately from the distant sky. The synthetic checks cover a small high window, a covered terrace and a doorway transition. They do not predict the frame rate in a specific location.

**PT-BR** A versão de teste 2 detecta janelas menores e clareia as sombras próximas em contraluz. Ela limita o excesso de luz da névoa e trata os reflexos próximos sob uma cobertura sem escurecer o céu distante. Os testes simulam uma janela alta, uma varanda coberta e a passagem por uma porta. O FPS ainda precisa ser medido dentro do jogo.

## Native shader preparation / Preparação de shaders

**EN** The x64 title still runs through VODKA. It translates Xbox GPU programs to PC DXIL and the graphics driver compiles them for the selected D3D12 adapter. This test uses the same replacement programs as gameplay when checking pipelines. It also applies the window brightness curve after blending nearby surfaces with distant light. Resolution and image quality presets stay unchanged.

**PT-BR** O executável x64 continua usando o VODKA. Ele traduz os shaders do Xbox para DXIL de PC e o driver compila o resultado para a placa selecionada no Direct3D 12. Este teste usa as mesmas substituições do jogo ao verificar os shaders e controla o brilho da janela depois de misturar as superfícies próximas com a luz externa. A resolução e os ajustes de qualidade ficam como estavam.

### Optional offline check / Verificação opcional sem abrir o jogo

With an existing profile, run from the extracted folder. Com um perfil existente, execute na pasta extraída. Adjust both paths for your installation. Ajuste os dois caminhos para a sua instalação.

```powershell
$game = 'D:\Games\XboxSeriesTitle'
$env:LARP_CACHE_DIR = "$env:APPDATA\app.skuza.vodka\cache"
$env:LARP_DATA_DIR = "$env:APPDATA\app.skuza.vodka\data"
$ini = "$env:LARP_DATA_DIR\7952987A\settings.ini"
.\vodka.exe prepare-shaders --prepare-mode replacements --settings $ini "$game\shaders.rpf"
```

`replacements` warms the translation cache and checks only replacement pipelines. `full` also checks other translated programs. The optional `--settings` reads the existing screen effects without saving changes. Pipeline checks use stand-in graphics stages where required. They do not measure in-game frame rates.

`replacements` prepara o cache e verifica apenas os programas substitutos. `full` também verifica os outros programas traduzidos. A opção `--settings` lê os efeitos sem salvar alterações. Alguns testes usam etapas gráficas simuladas e não medem os FPS no jogo.

## What Was Changed (vs. VODKA 0.7.0)

GPUs below DXR Tier 1.1 (such as GTX 1660 6 GB) lack `D3D12_RAYTRACING_TIER_1_1` inline `RayQuery` support. On upstream VODKA 0.7.0, replacement shaders that use ray queries are rejected by D3D12 with `0x80070057`, leaving diffuse indirect lighting and reflections broken or pitch black.

Key modifications in this repository:

- **GTX 1660 revision 5** corrects the fog filter on the diffusion passes the game actually runs, including the `HeatHaze` variants and the full-resolution scene colour UAV. It also limits indoor smoke from alpha particles (sky-probe fallback, OIT resolve and non-temporal volumetrics). Daylight through glass and onto nearby terraces is compressed. Reflection specks on angled floors are repaired. The default indirect light is raised to `1.05`. On cards under 6 GiB, VRAM headroom is reserved from the first frame and mapped windows are capped at 128 MiB. Measured on a GTX 1660 at 1280×720: surface filter about 0.22 ms, fog correction about 0.12 ms.
- **GTX 1660 revision 4** softens intense white daylight seen through doors and windows from indoors. It keeps the view brighter than nearby surfaces and applies a small shadow lift when a bright opening is in view. It also reduces light added by fog over dark subjects. The window filter runs on HDR input before XeSS or FSR. It cannot recover detail already clipped by the game. The lighting shaders reuse depth weights and rotate the same eight occlusion samples with a single sine and cosine pair per pixel.
- **GTX 1660 revision 3** limits excessive fog and diffusion blur indoors. It compares the scene before and after the fog blend, so it can recover contrast on silhouettes while preserving light sources that were already in the image. It also checks two wider rings of pixels at similar depth to catch clusters of white specks on fabric and door frames. The brightness limit follows the middle range of the current HDR image. The fog correction runs independently of the XeSS/FSR surface filter.
- **GTX 1660 revision 2** filters the HDR scene before XeSS or FSR builds its frame history. It checks nearby pixels at similar depths to remove isolated white specks on surfaces such as bedding and door frames. A separate brightness limit softens large cool-white patches indoors. The filter skips distant views and fades out as more sky becomes visible. It requires ambient estimation, HDR and inverted depth. Native rendering without XeSS or FSR retains revision 1's lighting changes.
- **`crates/larp-gpu/src/host.rs`**: Added `host_if_initialized()` and `raytracing_tier(device)` to query the active adapter's DXR tier.
- **`crates/larp-gpu/src/rt.rs`**: Added `host_queries()`, returning `false` on GPUs below DXR Tier 1.1.
- **`crates/larp-gpu/src/ambient.rs`**, **`draw.rs`**, **`pipeline.rs`**, **`pipeline/make.rs`**:
  - **GTX 1660 revision 1** uses the screen-derived estimate alone in enclosed rooms. It blends the original probes back in as the camera sees more sky. This removes the path that let isolated white probe values through the old brightness cap.
  - The reflection filter now runs after both `CS_RayMiss` and `CS_ResolveScreenSpace` (including GBuffer SSR). It limits bright indoor reflections on eyes, floors and glass while preserving dim highlights. It checks the surface layer, output binding, format and half-resolution dimensions before the extra pass. Water and unknown layers are skipped.
  - Added **`Role::Air`** and **`Role::AirProbe`** (`CS_SpatialFilterAlpha`, `CS_GatherAndShadeAlpha_Fallback`, `CS_AccumulateLocalLightInscatteringVolume`, `CS_ProcessScatteringVolume`, `CS_RayMiss_Volumetrics`, `CS_ResolveVolumetrics`, `CS_TransmissionVolumetricsTemporal`) with depth-based enclosure estimation to soft-compress indoor volumetric fog and bar/club smoke relative to room radiance (`LARP_AMBIENT_AIR`, default `1.0`).
  - Optimized GPU pass occupancy (`32x18` cell grid, parallel `groupshared` tree reduction in `mean`, `8x8` Turing-warp `groupshared`-tiled `gather`, skipping neighbor depth/SSAO work when `c.z >= 400.0` so probe cleanup still runs behind transparent windows, `rsqrt`, and targeted per-resource `D3D12_RESOURCE_UAV_BARRIER`s).
- **`crates/larp-gpu/src/shadow.rs` & `texheap.rs`** (6 GB VRAM Spill & Stutter Fix):
  - Capped `title memory copies` on `< 6 GiB` VRAM budgets to `256 MiB` (`LARP_CARD_COPIES_MB`) so copies do not push streamed textures into shared system RAM over PCIe.
  - Reduced D3D12MA texture pool blocks to `16 MiB` on `< 6 GiB` VRAM budgets (`LARP_TEX_BLOCK_MB`) to cut `heaps' free space` slack.
- **`crates/larp-gpu/src/shader_replace.rs`**, **`shaders/tier10/`**, **`apps/larp/build.rs`**:
  - Bundled 64 pre-compiled DXR Tier 1.0 replacement shaders (`shaders/tier10/*.dxil`).
  - Updated `shader_replace.rs` to select `tier10/` variants when `!host_queries` and strip unsupported RTAS / structure-walk root signature bindings (`is_rtas_slot`, `SLOT_MEMORY`, `SLOT_FAULTS`, `SLOT_RT_COUNTS`, `is_positions_slot`, `USER_RTAS`).
  - Wired `shaders/tier10/` copying and staging directly into `apps/larp/build.rs`.
- **`scripts/launch-gtx1660.ps1`, `scripts/settings-gtx1660.ini` & `scripts/package-gtx1660.ps1`**: Portable launch script configured for 6 GB / DXR Tier 1.0 GPUs (`LARP_RT=off`, `LARP_AMBIENT_AIR=1.0`, `LARP_MIP_BIAS=auto-soft`, `LARP_CARD_COPIES_MB=192`, `LARP_TEX_BLOCK_MB=16`, `--console series-s`, `--card-budget 4200`, `--stream-budget 1400`, `LARP_KEPT_MIPS_MB=64`, while preserving explicit caller env overrides), plus a ready-to-use `settings-gtx1660.ini` preset (**Intel XeSS 3.0 Quality** + **Turing hardware VRS**) and reproducible ZIP packager.

---

## Quick Start (Windows x64)

**Testing alongside R5** — Extract the test ZIP into its own folder. Keep your current installation and settings for comparison.

1. Download **`vodka-gtx1660-v0.7.0-r5-native.8.6-win64.zip`** and **`SHA256SUMS.txt`** from the [release](https://github.com/Eduardo-p86/vodka-gtx1660/releases/tag/v0.7.0-gtx1660.5-native.8.6).
2. Verify the download integrity in PowerShell:
   ```powershell
   Get-FileHash -Algorithm SHA256 .\vodka-gtx1660-v0.7.0-r5-native.8.6-win64.zip
   Get-Content .\SHA256SUMS.txt
   ```
3. Extract the ZIP to a writable folder outside your game directory (for example, `C:\VODKA-GTX1660`).
4. Download the required Direct3D 12 Agility SDK and optional runtimes (FSR, Intel XeSS, SDL3):
   ```powershell
   .\scripts\get-runtimes.ps1 -Components D3D12,FSR,XeSS,SDL3
   ```
5. For a new profile, the optional `settings-gtx1660.ini` preset uses XeSS Quality and XeSS frame generation at 2×, with several effects set to low. To use it, copy it as `settings.ini` inside your VODKA title folder (e.g., `%APPDATA%\app.skuza.vodka\data\7952987A\settings.ini`). Keep your existing file when upgrading to preserve your graphics settings.
6. Launch the game using the included GTX 1660 script:
   ```powershell
   .\launch-gtx1660.ps1 -GameDir "D:\Path\To\Your\Game"
   ```
   Optional parameters:
   - `-Console series-s` (default, recommended for 6 GB VRAM) or `-Console series-x`
   - `-CardBudget 4200` / `-StreamBudget 1400` / `-Workers 6`
   - `-SkipToIIS` (passes `-skipToIIS` to the title)
   - `-NoXeSSFG` disables XeSS frame generation for one run when `frame_generator = xess`. It leaves the upscaler, resolution and saved settings alone. The displayed FPS can drop because it excludes generated frames. This switch does not affect FSR or DLSS frame generation.
   - `-LightingLog` creates a local `lighting-*.log` next to `vodka.exe` when a lighting pass runs. Each pass appears once. Look for `FogComposite`, `Scatter` or `ScatterIndirect`, `Diffusion` and `Surface`. The log contains technical pass information only. It does not record frames or upload data.

> **Important Note on Official VODKA Launcher Updates:**
> If you also have the upstream VODKA GUI launcher installed and it offers an upstream update, **click "Later"**. Installing an upstream update overwrites `vodka.exe` with an official binary that does not contain this DXR Tier 1.0 / GTX 1660 lighting fix.

---

## Início Rápido (Português BR)

**Teste ao lado da R5** — Extraia o ZIP de teste em outra pasta. Mantenha a instalação e as configurações atuais para comparar as duas versões.

A R5 corrige o filtro de névoa nas etapas de difusão que o jogo usa de fato (inclusive as variantes `HeatHaze`). Ela também limita a fumaça de partículas em ambientes internos e comprime a luz do dia vista pelo vidro. Além disso, remove pontos brilhantes do piso visto em ângulo, aumenta a luz indireta padrão para `1.05` e reserva VRAM desde o primeiro quadro em placas de 6 GB. A R5 também usa a distância até o teto para distinguir uma porta grande de uma vista a céu aberto. Ela corrige o excesso de luz em duas etapas posteriores de névoa, considera janelas com vidro ao clarear personagens em contraluz e limita o brilho de áreas externas vistas de dentro. O filtro não recupera detalhes que o jogo já transformou em branco uniforme.

Quando o XeSS gera quadros e a memória está apertada, o VODKA deixa mais espaço livre antes de colocar cópias opcionais na VRAM. As novas verificações da névoa também têm custo na GPU. Para comparar o desempenho, use a mesma cena e acompanhe o tempo por quadro e o FPS renderizado, sem contar os quadros gerados.

1. Baixe **`vodka-gtx1660-v0.7.0-r5-native.8.6-win64.zip`** e **`SHA256SUMS.txt`** na [versão publicada](https://github.com/Eduardo-p86/vodka-gtx1660/releases/tag/v0.7.0-gtx1660.5-native.8.6).
2. Extraia o ZIP em uma pasta dedicada fora da pasta do jogo.
3. No PowerShell, dentro da pasta extraída, baixe os runtimes necessários (D3D12 Agility SDK, FSR, Intel XeSS e SDL3):
   ```powershell
   .\scripts\get-runtimes.ps1 -Components D3D12,FSR,XeSS,SDL3
   ```
4. Para um perfil novo, o arquivo opcional `settings-gtx1660.ini` usa XeSS Qualidade, geração de quadros XeSS em 2× e vários efeitos em qualidade baixa. Para usá-lo, copie o arquivo como `settings.ini` na pasta do jogo dentro de `data` (por exemplo, `%APPDATA%\app.skuza.vodka\data\7952987A\settings.ini`). Se estiver atualizando, mantenha o arquivo atual para preservar suas configurações.
5. Execute o script otimizado para GTX 1660 (6 GB / DXR Tier 1.0):
   ```powershell
   .\launch-gtx1660.ps1 -GameDir "C:\Caminho\Para\O\Jogo"
   ```
   Se você usa `frame_generator = xess`, acrescente `-NoXeSSFG` ao comando para desligar a geração de quadros XeSS só nessa sessão. O FPS exibido pode cair porque passa a contar apenas os quadros renderizados. A opção mantém a resolução e a qualidade do XeSS e não afeta a geração de quadros FSR ou DLSS.

   A opção `-LightingLog` cria um arquivo local `lighting-*.log` ao lado de `vodka.exe` quando um filtro de iluminação é usado. Procure `FogComposite`, `Scatter` ou `ScatterIndirect`, `Diffusion` e `Surface`. Cada etapa aparece uma vez. O registro contém apenas dados técnicos, sem capturas de tela ou envio pela internet.
6. Se usar o launcher oficial do VODKA e aparecer pedido de atualização para `v0.7.1`, **clique em "Later"**, pois atualizar sobrescreve o `vodka.exe` corrigido.

---

## Environment Variables (Lighting & Tier 1.0 Tuning)

| Variable | Description |
| --- | --- |
| `LARP_RT=off` | Disables hardware ray tracing on DXR Tier 1.0 GPUs. |
| `LARP_AMBIENT=1.05` | Sets the indirect lighting estimate. The default is `1.05`. Use `0`/`off` to disable the fallback or `constant:<level>` for flat ambient lighting. |
| `LARP_AMBIENT_SHADE=1.2,0.7` | Sets crease shading strength and radius in metres. |
| `LARP_AMBIENT_AIR=1.0` | Scales the indoor fog, scattering and diffusion limits. Set to `off` to leave these passes untouched. |
| `LARP_AMBIENT_SPECULAR=0.45` | Scales stand-in reflection intensity (lower avoids glowing indoor eyes/floors/glass). |
| `LARP_MAPPED_WINDOWS_MB=128` | Caps mapped loose-memory windows in VRAM (auto `128 MiB` on `< 6 GiB` GPUs, `64..4096`). |
| `LARP_CARD_COPIES_MB=192` | Caps optional GPU buffer mirrors. The overlay's title memory copies total also includes other allocations and can exceed this value. |
| `LARP_TEX_BLOCK_MB=16` | Sets D3D12MA streamed-texture heap block size (auto `16 MiB` on `< 6 GiB` GPUs). |
| `LARP_MIP_BIAS=auto-soft` | Applies `log2(render/display)` mip bias during upscaling (XeSS/FSR) for cleaner foliage/hair. |
| `LARP_SHADER_REPLACE=<dir>` | Overrides the replacement shader directory (must keep `tier10/` inside). |
| `LARP_KEPT_MIPS_MB=64` | Caps kept mipmap pool for 6 GB VRAM stability. |
| `LARP_SUBRENDER_WORKERS=6` | Subrender / pipeline worker count. |
| `LARP_LAZY_PIPELINES=1` | Defers full pipeline replay until needed. |

---

## Build from Source

Prerequisites:
- Windows 10/11 x64
- Rust toolchain (pinned in `rust-toolchain.toml`)
- Visual Studio 2022 / Build Tools with Desktop C++ x64 workload & Windows 10/11 SDK (`dxc.exe`)

From a Developer / `vcvars64.bat` shell in the repository root:

```cmd
cargo test -p larp-gpu ambient
cargo test -p larp-gpu shader_replace
cargo test -p larp-gpu texheap
cargo test -p larp-gpu card_most_caps_six_gb_gpus_and_respects_override
set VODKA_BUILD_ID=v0.7.0-gtx1660.5-native.8.6-portable
cargo build --locked --release -p larp
```

To check D3D12 output on a hardware adapter, run the following in PowerShell. This test uses synthetic textures and needs no game assets. It checks two HDR formats, a bright cluster, window contrast, coloured lights, backlit shadows and a light shaft over a silhouette. It measures the surface filter, fog correction, ambient lighting and reflections separately. Each timing averages 16 passes at 1280×720, with half-resolution reflections. The fog timing includes the snapshot copy. These measurements cover only the listed passes. To compare rendered FPS, use the same scene and settings and exclude generated frames.

```powershell
$env:LARP_AMBIENT = '1.05'
$env:LARP_AMBIENT_SHADE = '1.35,0.75'
$env:LARP_AMBIENT_SPECULAR = '0.45'
$env:LARP_AMBIENT_AIR = '1.0'
cargo test --locked -p larp-gpu --lib ambient -- --include-ignored --nocapture --test-threads=1
```

The release binary is written to `target\release\vodka.exe`, and replacement shaders (including `tier10\` and `nvidia-od\`) are staged automatically to `target\shader-replace\`. For portable distribution across Intel and AMD CPUs, leave `-C target-cpu` unset.

To package the portable Release ZIP and generate `SHA256SUMS.txt` under `dist\`:

```powershell
.\scripts\package-gtx1660.ps1
```

---

## License and Credits

This project is licensed under **GPL-3.0-or-later** ([LICENSE](LICENSE)). Third-party components retain their original licenses in `crates/larp-gpu/d3d12ma/` and `crates/larp-ultrawide/CREDITS.txt`.

Upstream projects and contributors:
- **VODKA** by [skuza](https://github.com/skuza-oss/vodka) (v0.7.0 base)
- **VIctory** by Marvisak and contributors ([Marvisak/VIctory](https://github.com/Marvisak/VIctory))
- **XCL** by ivall and contributors ([ivall/xcl](https://github.com/ivall/xcl))
- **larpcity/larp** and contributors ([larpcity/larp](https://github.com/larpcity/larp))
- **Darner** ([TrustNo1/Darner](https://git.gtahub.st/TrustNo1/Darner)), **VI-Ultrawide** ([outcome/VI-Ultrawide](https://github.com/outcome/VI-Ultrawide)), **OceanDrive**, **GIMZZY**, **DropItLikeItsHot**, **MiniXS**, **Boxon**, **Tequila**, and **vodka-rdna** (see [CHANGELOG.md](CHANGELOG.md) and upstream notices).
