# Runestones

> **Status:** Beta (`0.1.0`) — Horizon Mod API `0.2`

Monumentos de viagem rápida inspirados em **Waystones**, escritos em **Rust/WASM** para o **Horizon**.

## Recursos

- **3 variantes de Runestone:** Pedra (`stone_runestone`), Musgosa (`mossy_runestone`) e Ardósia (`deepslate_runestone`).
- **Itens:** Fragmento Rúnico (`rune_shard`), Pergaminho de Retorno (`recall_scroll`), Pergaminho Vinculado (`bound_scroll`) e Pedra de Viagem (`travel_stone`, 64 usos).
- **Nomeação imediata:** ao colocar uma Runestone no chão, ela já é sintonizada automaticamente e abre a tela pronta para você digitar o nome.
- **Viagem entre dimensões:** Overworld, Nether e End com proteção contra remoção indevida de runestones em chunks ou dimensões descarregadas (`level.is_loaded`).
- **Persistência segura:** salva o registro em `world.tsv` com backup automático (`world.tsv.corrupt.bak`) em caso de arquivo corrompido.
- **Tradução completa:** suporte a `pt_br` e `en_us` no servidor, comandos e interface.
- **Segurança contra explosões:** `explosion_detonate` impede que explosões destruam runestones registradas e criem entradas órfãs.
- **Comandos:** `/runestones list`, `/runestones tp <target>`, `/runestones rename <id> <new_name>`, `/runestones global <id> <true|false>`, `/runestones info`.

## Instalação

1. Copie `runestones.hmod` para `%APPDATA%\horizon\horizon-mods\` (Windows) ou `~/.local/share/horizon/horizon-mods/` (Linux).
2. Ative `mod.runestones:true` em `horizon-mods.txt`.
3. Reinicie o Horizon.

## Build & Verificação

```powershell
cargo test --workspace
Set-Location mod
cargo-horizon-mod build --wasm
cargo-horizon-mod check .\target\horizon-mod\runestones.hmod --json
```

## Licença

[MIT](LICENSE)
