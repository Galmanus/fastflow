# Overnight report — the instant lane (2026-11-02)

Gui: você pediu o 10x e vencer o IslandDAO. O 10x do Vineland é colapsar o
pagamento de **213 transações / ~10 min** para **uma transação / segundos**.
Construí e **medi** isso esta noite. Nada subiu pra prod (deploy e push esperam
sua palavra). Tudo local, compila offline, verificado com número real.

## O resultado, medido nesta sessão (LiteSVM)

| | hoje (sovereign) | instant lane (construído) |
|---|---|---|
| transações pra verificar | **213** | **1** |
| tx de verificação mais cara | 1.208.842 CU | **80.209 CU** |
| só a verificação Groth16 | — | **79.253 CU** (6% do teto de 1,4M) |
| proof on-chain | ~194 KB | ~256 bytes |
| pool paga? | sim | **sim, pool INALTERADO** |
| redirecionar o pagamento? | não | **não (tamper recusado)** |

A demo e2e (`client/tests/groth16_e2e.rs`): o **mesmo** `programs/vineland-pool`,
sem uma linha mudada, liquidou um saque a partir de um buffer finalizado por
**uma** transação Groth16 (recipient 980.300, treasury 19.700). Trocar o
recipient quebra a verificação (`Custom(1)`): o pagamento é ligado por cripto
aos campos (root, nullifier, action, round, recipient), o relayer não desvia.

## O que é real e o que falta (sem enrolação)

**Real, verificado:**
- Verificador Groth16/BN254 correto (`client/src/groth16.rs`): 4/4 testes
  (aceita válido, rejeita input adulterado, rejeita proof adulterado, identidade
  de negação de pareamento).
- Programa on-chain (`programs/vineland-groth16/`) + custo de 1 tx medido.
- e2e com o pool inalterado + binding criptográfico aos campos.

**Falta (os 20% que são o núcleo cripto):** o **circuito**. A chave e o proof de
hoje são construídos a partir de expoentes conhecidos, pra medir o verificador:
não há circuito, nem trusted setup, nem soundness. Um `true` hoje diz "existe um
proof Groth16 pra esses inputs", não "existe uma prova de membership riverrun". O
circuito de produção verifica os dois Circle-STARK. **Não dá pra fazer com rede
offline + SP1 não instalado aqui**: deixei roteirizado (`docs/groth16-instant-lane/`).

## O tradeoff honesto (pra você decidir a narrativa)

Groth16/BN254 **não é pós-quântico** (par quebra sob quântico, exige trusted
setup). O Circle-STARK é hash-only, pós-quântico. Por isso virou **lane**, não
troca: mantém a sovereign lane (pós-quântica, 213 tx) pra quem quer a garantia
inteira, e a instant lane (1 tx) pra quem precisa de velocidade (agentes, folha
em escala). Essa é a jogada de produto e de pitch: "computação pós-quântica,
verificada on-chain em uma transação".

## Bônus sound e já shippável: upload do relayer

`client/src/bin/relayer.rs`: troquei o upload serial dos ~192 WRITEs pela
primitiva `land_all_with` (já existia no código, feita pra isso). Preserva a
cripto, compila. Mede o ganho de wall-clock com um saque real no devnet antes de
subir.

## Também: carteira ativa persiste no reload

`dashboard/src/App.jsx`: a carteira ativa agora persiste em `localStorage`
(com try/catch), então quem escolheu uma carteira conectada não volta pra
embedded ao atualizar a página. Build do dashboard valida.

## Precisa de você

1. **Decisão de deploy** (não fiz): subir `vineland-groth16` e/ou o relayer novo.
2. **Rodar `docs/groth16-instant-lane/prove.sh`** numa máquina com rede + SP1 pra
   gerar a chave/proof de produção e fechar os 20%.
3. Revisar os commits? Não commitei nada: deixei a árvore suja pra você olhar
   (`git status` abaixo). Posso organizar em commits quando acordar.

## Arquivos

Novos: `client/src/groth16.rs`, `client/tests/groth16_onchain.rs`,
`client/tests/groth16_e2e.rs`, `programs/vineland-groth16/`,
`docs/groth16-instant-lane/` (PLAN.md + prove.sh + sp1-guest.rs), este relatório.
Editados: `client/Cargo.toml` (deps groth16/ark de teste), `client/src/lib.rs`
(`pub mod groth16;`), `client/src/bin/relayer.rs` (land_all).
Intocados: a sovereign lane, o pool, a Wave.

Como reproduzir: `docs/groth16-instant-lane/PLAN.md`, seção "How to reproduce".
