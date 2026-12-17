# Padel AR

Jogo de padel controlado pelo corpo, em duplas ou 1 contra 1. A webcam vê você e sua raquete de
pingue-pongue, e o jogo vai para o projetor ou a TV. Tudo em Rust, rodando só no
seu PC: nenhuma imagem é enviada, e só há gravação se você apertar `F9`.

## Montagem

- Webcam **perto da tela projetada** (embaixo ou em cima), apontada para você.
- Você de 1,5 a 3 m da câmera, aparecendo da cabeça ao quadril.
- Luz em você. No escuro a webcam cai para 15 fps e borra a raquete.
- Lado **colorido** da raquete (vermelho, por exemplo) virado para a câmera. Evite
  camisa ou parede da mesma cor. Se os dois lados forem pretos, cole um papel colorido.
- Espaço livre em volta, e raquete bem firme na mão.

## Como jogar

1. `Jogar com a webcam` e fique no centro.
2. Encoste a raquete no círculo: o jogo aprende a cor.
3. Dê um golpe de teste e **levante a raquete acima da cabeça** para começar.

| Movimento | Resultado |
|---|---|
| Golpe rápido | Bola forte e funda |
| Golpe lento | Bola curta |
| Braço para a esquerda/direita | Direção da bola |
| Braço para cima | Lob |
| Braço para baixo com a bola alta | Smash |

O anel no chão fecha no instante ideal do golpe. A bola vai para o lado do movimento;
adiantar abre mais o ângulo e atrasar segura no meio.

**Para o golpe ser bem reconhecido**, arme antes: abra o braço (ou cruze, no revés) e
então bata. Levar o braço para trás não conta como golpe. Para o lob, comece embaixo;
para o smash, comece no alto.

**Partida:** *Duplas* (com parceiro da máquina) ou *1 contra 1*.

**Movimento:** no *Automático* o boneco corre sozinho; no *Misto* seu deslocamento
ajuda; no *Livre* só o seu corpo o move para os lados.

## Teclas

| Tecla | Ação |
|---|---|
| `F11` ou `F` | Tela cheia |
| `F3` | Medidas de latência e fps |
| `[` e `]` | Compensação de atraso manual (desliga o ajuste automático) |
| `F9` | Grava 20 s da câmera em um arquivo `.prec`, ao lado do jogo |
| `C` | Mostra ou esconde a câmera |
| `M` | Som |
| `Esc` | Pausa |

**Compensação:** o jogo se ajusta sozinho pelos seus primeiros golpes. Ligue o *modo
jogo* do projetor: é onde costuma estar a maior parte do atraso.

**Golpe não reconhecido?** Aperte `F9` e jogue 20 s. O arquivo `.prec` contém as imagens
da câmera e permite repetir exatamente os mesmos golpes com `--replay ARQUIVO`.

## Opções de linha de comando

| Opção | Efeito |
|---|---|
| `--camera N` | Escolhe a webcam |
| `--tela-cheia` | Abre em tela cheia |
| `--fps N` | Limite de quadros (padrão 120) |
| `--vsync` | Sem cortes na imagem, com um pouco mais de atraso |
| `--qualidade 0..3` | Fixa a resolução interna (0 = 100%, 3 = 45%) |
| `--stats` | Abre com as medidas na tela |
| `--replay ARQUIVO` | Repete uma gravação `.prec` (ou pasta de .jpg) no lugar da webcam |

## Como a latência é mantida baixa

- Sem filas: câmera, pose e jogo rodam em threads separadas e sempre usam o dado mais novo.
- A raquete é seguida pela cor em todos os quadros da câmera (2 a 4 ms). A IA de pose
  (MoveNet, 192x192, só CPU) roda em paralelo e não segura a raquete.
- O golpe é reconhecido no começo do movimento; a força é atualizada até o pico.
- Golpe rápido borra a raquete: o jogo procura a cor diluída que acabou de aparecer.
- Punho e cotovelo, que vêm da pose mais lenta, são girados junto com a raquete atual.
- O instante de cada quadro vem da câmera, não da chegada ao programa.
- O golpe vale pelo momento em que o braço se moveu, não por quando o jogo soube dele.
- A espera do limitador de fps vem antes da leitura da câmera.
- A resolução 3D diminui sozinha se o PC não acompanhar.

## Compilar

```
cargo run --release
```

Precisa do Rust e, no Windows, do Visual Studio Build Tools (C++). No Linux:
`libasound2-dev libx11-dev libxi-dev libgl1-mesa-dev libclang-dev`.

`cargo test --release` joga partidas inteiras sem tela e simula jogadores com atraso,
borrão e pouca luz (`cargo test --release reconhecimento -- --nocapture` mostra os números).

## Código

| Arquivo | Conteúdo |
|---|---|
| `src/vision/camera.rs` | Captura e escolha do formato |
| `src/vision/racket.rs` | Rastreamento da raquete por cor |
| `src/vision/swing.rs` | Reconhecimento do golpe |
| `src/vision/pose.rs` | Pose do corpo |
| `src/vision/record.rs` | Gravação para diagnóstico |
| `src/vision/sim.rs` | Jogador simulado que mede o reconhecimento |
| `src/game/` | Física, regras, placar, adversários |
| `src/render/` | Cena 3D e interface |
| `src/audio.rs` | Sons sintetizados |
| `src/calib.rs` | Calibração |

## Licenças de terceiros

MoveNet Lightning (Google): Apache 2.0, `assets/LICENSE-movenet.txt`.
Fonte Varela Round: OFL 1.1, `assets/LICENSE-fonte.txt`.
