# Padel AR

Pingue-pongue e padel controlados pelo corpo, com uma raquete de pingue-pongue ou só
com a mão. No pingue-pongue a raquete na tela é a sua: a bola só volta se você
realmente encostar nela. A webcam vê você e sua raquete de
pingue-pongue, e o jogo vai para o projetor ou a TV. Tudo em Rust, rodando só no
seu PC: nenhuma imagem é enviada, e só há gravação se você apertar `F9`.

## Montagem

- Webcam **perto da tela projetada** (embaixo ou em cima), apontada para você.
- Você de 1,5 a 3 m da câmera, aparecendo da cabeça ao quadril.
- Luz em você. No escuro a webcam cai para 15 fps e borra a raquete.
- Lado **colorido** da raquete (vermelho, por exemplo) virado para a câmera. Evite
  camisa ou parede da mesma cor. Se os dois lados forem pretos, cole um papel colorido.
- Espaço livre em volta, e raquete bem firme na mão.

## Reconhecimento

| Parte | Modelo | O que dá |
|---|---|---|
| Mão | MediaPipe Hand Landmarker (Google), 21 pontos 3D | ângulo da palma com sentido, distância pelo tamanho 3D, posição |
| Achar a mão perdida | MediaPipe Palm Detection | recomeça o acompanhamento sem depender do corpo |
| Corpo | MoveNet Lightning (Google), 17 pontos | ombros, braços e onde procurar a mão |
| Raquete | cor da borracha, em todos os quadros | posição rápida e precisa, avanço pelo tamanho |

Tudo roda no seu PC, só na CPU, em Rust puro (`tract`). A mão usa uma imagem de 480
linhas, recortada e girada em volta dela, como no MediaPipe original. Nos testes, os 21
pontos batem com o MediaPipe do Google com diferença de até 2 px.

**Com a raquete:** a cor dá a posição; a mão dá o ângulo da face, porque a raquete fica
paralela à palma. Assim o jogo sabe se a face está aberta ou fechada.

## Profundidade: quanto o braço vai à frente

O jogo monta o braço em 3D a partir do ombro, do cotovelo e do punho. Na imagem, cada
osso aparece encurtado quando entra ou sai da tela; como o tamanho dos ossos é
aprendido (quando você abre o braço de lado), o encurtamento diz a profundidade. O
tamanho da mão na imagem decide se o braço vai para a frente ou para trás. A rotação
do corpo vem da largura dos ombros e do lado para onde o nariz aponta, e o avanço é
medido na direção para onde o seu corpo olha, não na direção da câmera. Por isso a
câmera pode ficar de lado.

- Abra o braço de lado uma vez no começo: o jogo aprende o tamanho do seu braço.
- A raquete na tela fica na profundidade medida. A sombra dela mostra onde ela está;
  quando a bola chega na mesma profundidade, um traço amarelo liga as duas.
- Com a câmera bem mais alta que você e a mão fora de vista, a profundidade erra mais.

## Jogar com a mão

No menu, **Jogar com: A mão**. Não precisa de raquete: a sua mão é a raquete. A face
fica na palma, 30% maior que a raquete do nível, e segue o ângulo e o avanço da mão,
medidos em 3D, com o ângulo amaciado (o pulso não gira como um cabo). Se a mão sumir
por um instante, o jogo usa a cor da pele (aprendida pelo rosto) só perto de onde a mão
estava, e o pulso, até reencontrá-la.

- Mão aberta e de frente para a câmera é como a IA enxerga melhor.
- A mão na frente do rosto não é seguida pela cor: nesse trecho o jogo usa o pulso.
- Fundo ou roupa da cor da pele confundem; a calibração avisa. Manga comprida ajuda.
- Se a pele não puder ser aprendida (luz muito fraca ou branca), o jogo segue o pulso,
  que é mais lento e menos preciso.

## Pingue-pongue (padrão)

A câmera do jogo fica parada atrás de você, e você quase não precisa sair do lugar.
A raquete semitransparente na tela segue a sua, **inclinada como a sua**.

**A bola só volta se passar por dentro da raquete.** Posicione-a onde a bola vai
passar. O círculo amarelo mostra esse ponto: no Fácil desde cedo, no Normal só no fim,
no Difícil não aparece. Tamanho da raquete: 15 cm no Fácil, 12 cm no Normal e 9,5 cm
no Difícil.

**Para onde a bola vai é física**: reflexão na face inclinada, mais a velocidade da
raquete, com o atrito da borracha gerando efeito (topspin faz a bola cair, backspin faz
flutuar). O que a webcam mede da sua raquete:

| Medida | Como |
|---|---|
| Inclinação da face | a borracha redonda vira elipse quando inclinada |
| Avanço em direção à mesa | a raquete cresce na imagem ao se aproximar da câmera (medida com borda suave, abaixo do pixel) |
| Velocidade para os lados e para cima/baixo | trajetória da raquete na imagem |
| Velocidade no instante do contato | velocidade e aceleração das últimas medidas |

O que funciona, como na vida real:

- **Bloqueio:** raquete parada, face um pouco aberta (10° a 40°). Volta sempre.
- **Ataque:** escove a bola para cima com a face quase reta. Dá topspin.
- **Face muito aberta com golpe forte:** a bola sai por cima da mesa.

**Avanço:** a barra "avanço", à direita, mostra o que a câmera está vendo, e a raquete
na tela se projeta para a mesa quando você avança. O avanço é medido pelo tamanho da
raquete na imagem, com precisão de ~1% do diâmetro. Movimentos rápidos para os lados
borram a raquete; nesses quadros o tamanho não é usado, para não virar avanço falso. Um
golpe para a frente quase não anda na imagem e continua medido. Com a mão, o
encurtamento do braço também entra no cálculo.

**Limites de uma câmera só:**
- Ela não distingue face aberta de fechada no mesmo ângulo. O jogo decide pelo
  movimento: escovar para cima fecha a face (topspin), cortar para baixo abre
  (backspin), bater para baixo com a bola alta fecha (smash). Nos outros casos, abre.
- Inclinações pequenas, abaixo de ~15°, ficam no ruído e contam como face reta.
- Use o lado colorido da raquete virado para a câmera.

**Ajuda da dificuldade:** uma bola que sairia da mesa por pouco é puxada para dentro.
No Fácil até 90 cm fora, no Normal 45 cm e no Difícil 15 cm. Bola na rede às vezes é
salva no Fácil (80%) e no Normal (50%).

**Saque:** passe a raquete pela bola que fica quicando na sua frente.

**Atraso:** o jogo compara cada posição da raquete com a bola daquele mesmo instante,
então um golpe que a câmera entrega atrasado ainda vale. A compensação se calibra
sozinha pelas bolas que você tenta pegar (`[` e `]` ajustam à mão).

**Mouse:** a posição move a raquete e a roda inclina a face.

Games de 11 pontos, com 2 de vantagem; dois saques para cada um.

## Padel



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
MediaPipe Hand Landmarker e Palm Detection (Google), em ONNX por PINTO0309: Apache 2.0,
`assets/LICENSE-hand.txt`.
