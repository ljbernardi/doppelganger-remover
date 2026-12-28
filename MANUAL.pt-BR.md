# Doppelganger Remover: manual de operação

[English](MANUAL.md) | **Português**

Autor: [Lucas José Bernardi](https://carreira.bernardi.inf.br/)

## Abrir

No Windows, dê dois cliques em `doppel-remover.exe`. Na primeira vez pode aparecer "O
Windows protegeu o computador", porque o programa não é assinado: clique em "Mais
informações" e em "Executar assim mesmo".

No Linux, rode `./doppel-remover` na pasta do programa. Se der erro de permissão, rode
antes `chmod +x doppel-remover`.

O comando se chama `doppel-remover` nos dois sistemas. Até a versão 2.1 era
`duplicados`: se você tinha copiado esse arquivo para outra pasta ou criado um
atalho, troque pelo novo.

### Mudar para o português

O programa abre em inglês. Clique em **Settings**, no alto à direita, e escolha
**Português (Brasil)** em Language. A mudança vale na hora e é lembrada. Este manual
usa os nomes em português.

## Passo a passo na janela

1. Clique em **Escolher…** ou digite o caminho no campo Pasta.
2. Clique em **Procurar**. As subpastas entram na busca. **Cancelar** interrompe
   a qualquer momento.
3. Marque o que quer apagar, um a um ou com **Selecionar todos**.
4. Clique em **Apagar marcados** e confirme.

Os arquivos iguais aparecem em grupos, começando pelos que liberam mais espaço. A
seta abre e fecha o grupo. A caixa na linha do grupo marca as cópias e deixa de
fora o arquivo sugerido. Com o teclado, as setas andam na lista e a barra de
espaço marca.

### Selecionar todos

Os dois botões valem de uma vez para todos os grupos encontrados, inclusive os que
não estão aparecendo na tela. Eles diferem no arquivo que fica desmarcado:

- **o mais antigo**: fica o de data mais antiga, seja qual for o nome. Se as datas
  empatarem, fica o de nome original.
- **o original**: fica o de nome sem marca de cópia. Se o nome não decidir, fica o
  mais antigo.

A diferença aparece quando a cópia tem data anterior à do original. No grupo
abaixo, "o mais antigo" mantém `foto (1).jpg`, e "o original" mantém `foto.jpg`.

| Arquivo | Modificado |
|---|---|
| foto.jpg | 15/11/2023 |
| foto (1).jpg | 14/11/2023 |

A coluna Observação mostra os dois: "Sugerido" é o original, com o motivo, e "Mais
antigo" aparece quando é outro arquivo. Depois de selecionar todos você pode mudar
as marcas à mão. O programa só não deixa marcar o grupo inteiro: para apagar o
arquivo que sobrou, desmarque outro do mesmo grupo antes.

### Pastas vazias

Marque **Procurar pastas vazias** antes de clicar em Procurar. As pastas
encontradas aparecem no começo da lista, cada uma com sua caixa, e surge acima dos
botões a caixa **Marcar todas as pastas vazias**. Sem essa opção, nada disso
aparece.

Uma pasta conta como vazia quando não tem nenhum arquivo, nem nas subpastas. Se ela
só tem dentro outras pastas vazias, aparece uma vez, no nível mais alto, com o
número de subpastas na coluna Observação. Remover a de cima leva junto as de
dentro.

Não contam como vazias:

- a pasta que você escolheu para a busca;
- pastas com arquivo oculto, como `desktop.ini`, mesmo que o Explorador as mostre
  sem nada;
- pastas com arquivo de 0 byte, link, item sem permissão de leitura ou só na nuvem.

Aqui podem ser marcadas todas. Os botões "Selecionar todos, menos" valem só para os
arquivos, e **Desmarcar todos** limpa os dois. A remoção confere de novo se a pasta
está vazia e, se não estiver, ela fica no lugar e aparece nos avisos. Pastas que
ficarem vazias depois de apagar duplicados aparecem na próxima busca.

### Configurações

O botão **Configurações**, no alto à direita, abre o menu com:

- **Idioma**: English ou Português (Brasil). Muda também o formato de datas e
  números.
- **Tema da janela**: Automático, Claro ou Escuro. Automático segue o sistema
  operacional. O modo terminal usa as cores do próprio terminal.

As mudanças valem na hora, na janela e no `--cli`, e ficam gravadas em
`%APPDATA%\doppel-remover\settings.txt` no Windows e em
`~/.config/doppel-remover/settings.txt` no Linux. O tema escolhido em versões
anteriores é mantido.

### Miniaturas

Imagens mostram uma miniatura ao lado do nome. Pare o mouse sobre ela para ver
maior. Os formatos são JPG, PNG, GIF, WebP, BMP, TIFF e ICO. Fotos HEIC (iPhone),
RAW e SVG entram na busca normalmente, mas sem miniatura. Um "?" indica imagem
corrompida ou grande demais.

### Abrir um arquivo

O link **Abrir**, em cada linha, abre o arquivo no programa padrão do sistema. Dois
cliques na linha fazem o mesmo.

Abrir um programa ou script é o mesmo que executá-lo. Por isso, só documentos,
imagens, áudio, vídeo e compactados comuns abrem direto. Para qualquer outro tipo,
o programa pergunta antes. Na dúvida, responda "Não".

### Opções

- **Incluir arquivos e pastas ocultos**: desligada, ignora itens ocultos e os que
  começam com ponto. O total ignorado aparece no fim da busca.
- **Incluir arquivos vazios**: desligada, porque todo arquivo vazio é igual a outro.
- **Mandar para a Lixeira**: ligada. Desligada, a exclusão é definitiva.

- **Procurar pastas vazias**: desligada.

As opções de busca valem a partir da próxima vez que você clicar em Procurar.

## Modo terminal (--cli)

```
doppel-remover --cli
doppel-remover --cli PASTA
```

![Modo terminal](docs/terminal.pt-BR.png)

No Linux, ele roda no terminal em que foi chamado. No Windows, abre uma janela de
terminal própria.

Sem uma pasta no comando, ele começa pela tela de escolha. Digite o caminho ou
entre nas pastas com as setas e Enter (ou com o mouse), depois use F5 para
procurar.

| Tecla | Ação |
|---|---|
| Setas, PgUp, PgDn, Home, End | andar na lista |
| Espaço | marcar ou desmarcar |
| Enter | abrir ou fechar o grupo |
| F3 ou t | selecionar todos, menos o mais antigo |
| F4 ou g | selecionar todos, menos o original |
| F7 ou m | marcar todas as pastas vazias, se foram procuradas |
| F6 ou n | desmarcar todos |
| F9 ou Del | apagar os marcados |
| o | abrir o arquivo no programa padrão |
| v | ver a imagem em tamanho maior |
| F2 ou p | escolher a pasta |
| F5 ou r | procurar |
| F8 ou l | ligar ou desligar a Lixeira |
| h, z | incluir ocultos, incluir arquivos vazios |
| e | procurar pastas vazias |
| c | configurações |
| a | ver os avisos |
| Esc | cancelar o trabalho em andamento |
| F1 ou ? | ajuda |
| F10 ou q | sair |

Com o mouse, clique na caixa `[ ]` para marcar, no `-` ou `+` para fechar ou abrir
o grupo, em `[abrir]`, nas opções do topo e nos botões do rodapé. A roda rola a
lista. Se o seu terminal usar alguma tecla F para outra coisa, use a letra.

Em terminais com 120 colunas ou mais, a imagem selecionada aparece à direita,
desenhada com blocos coloridos. Ela dá para reconhecer a foto, não para ver
detalhes, e precisa de um terminal com cores de 24 bits. Em terminais estreitos,
use a tecla v.

## Como o programa decide

**O que é duplicado.** Arquivos com o conteúdo inteiro igual. Isso inclui os
metadados gravados dentro do arquivo, como EXIF de fotos e ID3 de músicas: duas
fotos visualmente iguais com EXIF diferente não são listadas. Nome e datas não
precisam ser iguais, porque quase sempre mudam entre cópias.

**O que é marca de cópia no nome.** Finais como `(1)`, `- Copia`, `- Copy`,
`(cópia)`, e começos como `Cópia de`. Finais como `_1` só contam quando o arquivo
sem esse final está no mesmo grupo, porque muitos nomes legítimos terminam em
número. `Filme (1999)` não é tratado como cópia.

**O que é mais antigo.** Vale a data de modificação e, se empatar, a de criação. A
modificação vem primeiro porque uma cópia costuma manter a data de modificação do
original, enquanto o Windows dá a ela uma data de criação nova. Diferenças de até
2 segundos na modificação contam como empate, porque pendrives arredondam a hora.

**O que fica de fora.** Links simbólicos, lixeiras e pastas virtuais do sistema.
Hardlinks (dois nomes para o mesmo arquivo) contam como um arquivo só. Arquivos do
OneDrive que estão só na nuvem não são baixados: o programa conta quantos são e
os lista nos avisos.

## Avisos

O botão **Avisos** aparece quando algum item não pôde ser lido, comparado ou
apagado, com o motivo. Nenhum arquivo listado ali foi apagado. Causas comuns:

- *sem permissão de acesso*: o arquivo é de outro usuário ou do sistema;
- *mudou depois da verificação*: alguém alterou o arquivo; procure de novo;
- *não foi para a Lixeira*: pendrives e pastas de rede no Windows costumam não ter
  Lixeira. Para apagar ali, desligue "Mandar para a Lixeira", sabendo que não há
  como desfazer.

## Cuidados

Evite pastas do sistema ou de programas instalados, onde cópias costumam ser
necessárias. O programa pergunta antes de procurar nelas. Se um atalho ou outro
programa apontar para um arquivo apagado, ele deixa de encontrar o arquivo.

Alguns programas criam pastas vazias de propósito e esperam encontrá-las. Em pastas
de programas, jogos ou projetos, confira antes de marcar todas.

No OneDrive, apagar um arquivo no computador também apaga na nuvem e nos outros
aparelhos ligados à conta. O programa lembra disso ao pedir a confirmação. Para
comparar também os arquivos que estão só na nuvem, clique na pasta com o botão
direito no Explorador, escolha "Sempre manter neste dispositivo", espere baixar e
procure de novo.

## Problemas comuns

- **O programa fechou com erro.** Ele mostra uma mensagem e grava os detalhes em
  `doppel-remover-error.txt`, na pasta do programa. Se não puder gravar ali, usa a
  pasta temporária (`%TEMP%` no Windows). A mensagem diz o caminho.
- **A janela não abre.** Ela precisa de OpenGL, que pode faltar em máquinas
  virtuais ou em acesso remoto. Use `doppel-remover --cli`.
- **Escolher… não faz nada no Linux.** Falta o seletor de pastas do sistema
  (`xdg-desktop-portal` ou `zenity`). Digite o caminho no campo.
- **Quadradinhos no lugar de letras.** A janela não tem as letras de alguns
  idiomas, como chinês e japonês. O arquivo é tratado normalmente.
