# Alive

Gravador de tela para Windows, feito em Rust, focado em **uma coisa só**: gravar a tela inteira ou uma janela de app em alta qualidade, com o menor custo de CPU possível.

![Alive](assets/logo.png)

## Recursos

- **Tela inteira ou janela específica** (Windows Graphics Capture)
- **Alta qualidade**: 30/60/120/144 fps, resolução nativa ou 4K/1440p/1080p/720p e bitrate de 5 a 200 Mbps
- **H.264 ou H.265/HEVC** com NVENC (GPU). Fallback automático para x264/x265 (CPU)
- **Zero-copy** na captura de tela inteira: `ddagrab` → NVENC, sem passar os frames pela RAM
- **Taxa de quadros constante (CFR)** de verdade, mesmo quando o desktop não muda
- **Escala Lanczos** de alta qualidade ao gravar janelas em resolução menor
- **Bandeja do sistema**: minimizar/ocultar mantém a gravação rodando
- **Atalhos globais** para iniciar/parar sem abrir a janela
- **Contagem regressiva**, captura de cursor e ocultação automática da janela ao gravar
- **Arquivos MP4** prontos para edição (`+faststart`), salvos em `Vídeos\Alive`
- Instalador com atalho no Menu Iniciar, entrada em **Aplicativos** e desinstalador

## Atalhos

| Ação | Atalho |
| --- | --- |
| Iniciar / parar gravação | `Ctrl + Shift + R` |
| Mostrar / ocultar a janela | `Ctrl + Shift + A` |

## Instalar

Compile e rode o instalador:

```powershell
cargo build --release
powershell -ExecutionPolicy Bypass -File installer\install.ps1
```

Ou dê dois cliques em `installer\AliveSetup.cmd`.

O instalador copia o app para `%LOCALAPPDATA%\Programs\Alive`, copia o `ffmpeg.exe` encontrado no PATH (ou o que estiver ao lado do instalador), cria o atalho no Menu Iniciar e registra o Alive em **Configurações → Aplicativos**.

Para remover: **Configurações → Aplicativos → Alive → Desinstalar**, ou rode `uninstall.ps1` na pasta de instalação.

### Requisitos

- Windows 10 1903+ ou Windows 11
- FFmpeg 6+ no PATH (o instalador tenta copiar automaticamente)
- Para NVENC: driver NVIDIA atualizado. Sem GPU, o app cai para x264/x265.

## Usar

1. Escolha **Tela inteira** ou **Janela do app**.
2. Ajuste resolução, FPS, bitrate e codec.
3. Clique em **Iniciar gravação** (ou `Ctrl + Shift + R`).
4. A janela vai para a bandeja. Pare com o mesmo atalho ou pelo menu da bandeja.
5. O arquivo aparece em `Vídeos\Alive` e nos **Recentes** da barra lateral.

### Linha de comando (para automação/testes)

```powershell
alive --list
alive --record --monitor 1 --duration 15 --fps 60 --bitrate 40 --resolution native --out teste.mp4
alive --record --window "Visual Studio Code" --fps 60 --bitrate 40 --resolution 1080 --cursor
```

## Comparação com o OBS

Medido nesta máquina: **Ryzen 7 5700X3D, 32 GB, RTX 4060 Ti, Windows 11 25H2, tela 2560×1440 @ 144 Hz**. OBS Studio 32.2.1, NVENC, 1440p60, 40 Mbps CBR, preset p7. Alive com NVENC p7, VBR 40 Mbps, lookahead 32, multipass fullres, temporal AQ, CFR.

| Métrica (tela inteira, 1440p60, ~40 Mbps) | OBS | Alive |
| --- | --- | --- |
| CPU do encoder (média de 8 s) | 0,78–0,95 s | **0,23–0,41 s** |
| Consumo médio de CPU | ~10–12% de 1 núcleo | **~3–5% de 1 núcleo** |
| Taxa de quadros | 60 fps | **60 fps CFR** |
| Bitrate entregue | 40,0 Mbps | 39,8–40,3 Mbps |
| VMAF (mesmo clipe, 40 Mbps) | 94,63 | 94,51 |
| Configuração padrão de qualidade | 3 Mbps / preset Small | **40 Mbps / p7 / AQ** |

**Por que o Alive ganha em desempenho:** na tela inteira ele usa `ddagrab` + NVENC sem copiar os frames para a CPU (zero-copy). O OBS composita a cena e faz o caminho GPU→CPU→GPU em vários casos. O resultado é ~2–3× menos CPU para a mesma qualidade e sem quadros perdidos.

**Qualidade:** no mesmo bitrate os dois empatam tecnicamente (VMAF 94,5 vs 94,6; a diferença é ruído). A vantagem do Alive é a configuração padrão: ele já grava a 40 Mbps com preset p7, enquanto o perfil do OBS testado estava em 3 Mbps. Se você igualar o OBS em 40 Mbps, a qualidade fica equivalente — mas o Alive continua usando cerca de metade da CPU. O slider do Alive vai até 200 Mbps para quem quer arquivos praticamente sem perdas.

**Onde o OBS ainda é melhor:** áudio do sistema/microfone, cenas com múltiplas fontes, overlays, transições e transmissão ao vivo. O Alive é deliberadamente focado em gravação de tela/window.

## Como funciona

- **Tela inteira**: FFmpeg `ddagrab` (DXGI Desktop Duplication) → NVENC, sem cópia para CPU. Resoluções menores usam escala na GPU; se o driver não suportar o caminho direto, o app cai sozinho para Windows Graphics Capture. Em setups com mais de um monitor, o app usa WGC para garantir que a tela escolhida seja a correta.
- **Janela**: Windows Graphics Capture via `windows-capture`, frames convertidos para BGRA e enviados ao FFmpeg/NVENC. Um encoder dedicado mantém a cadência constante e duplica o último frame quando necessário.
- **Fallback**: se NVENC não estiver disponível, o app usa `libx264`/`libx265` na CPU automaticamente.
- **UI**: egui/eframe, com bandeja (`tray-icon`) e atalhos globais (`global-hotkey`).

## Estrutura

```
src/
  main.rs      entrada, CLI e instância única
  app.rs       interface, bandeja, atalhos e estado
  capture.rs   captura WGC + caminho zero-copy ddagrab
  ffmpeg.rs    descoberta, presets NVENC/x264/x265 e processo de encode
  settings.rs  preferências e cálculo de resolução
assets/        logo (PNG/ICO/SVG)
installer/     instalador e desinstalador
```
