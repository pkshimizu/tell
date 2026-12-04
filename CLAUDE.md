# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

This is an Electron desktop application built with React and TypeScript using the electron-vite build system. The application follows Electron's standard multi-process architecture.

## Development Commands

```bash
# Install dependencies
npm install

# Development mode with hot reload
npm run dev

# Type checking
npm run typecheck              # Check both node and web
npm run typecheck:node         # Check main/preload processes only
npm run typecheck:web          # Check renderer process only

# Code quality
npm run lint                   # Run ESLint
npm run format                 # Format with Prettier
npm run fix                    # Run format, lint, and typecheck

# Build
npm run build                  # Type check + production build
npm run build:mac              # Build macOS app
npm run build:win              # Build Windows app
npm run build:unpack           # Build without packaging (for testing)

# Database (Drizzle ORM)
npm run db:generate            # Generate migration files from schema
npm run db:migrate             # Apply migrations to database
npm run db:push                # Push schema directly to database (dev only)
npm run db:studio              # Launch Drizzle Studio (GUI tool)
```

## Architecture

### Process Structure

The application follows Electron's standard three-process architecture:

1. **Main Process** (`src/main/`) - Node.js environment that controls application lifecycle and creates browser windows
2. **Preload Scripts** (`src/preload/`) - Bridge between main and renderer processes with secure IPC exposure via contextBridge
3. **Renderer Process** (`src/renderer/`) - React application running in the browser window

### Path Aliases

Path aliases are configured for cleaner and maintainable imports. **Always use absolute path imports with aliases instead of relative paths** (e.g., `./` or `../`).

Available aliases:

- `@renderer/*` → `src/renderer/*`
- `@main/*` → `src/main/*`
- `@preload/*` → `src/preload/*`
- `@resources/*` → `resources/*`

These work in both main process (tsconfig.node.json) and renderer process (tsconfig.web.json).

**Example:**

```typescript
// ✅ Good - use path aliases
import TText from '@renderer/components/display/text'
import { theme } from '@renderer/theme'
import icon from '@resources/icon.png?asset'

// ❌ Bad - avoid relative paths
import App from './App'
import { theme } from './theme'
import icon from '../../resources/icon.png?asset'
```

ESLint is configured to enforce this rule with `import/no-relative-parent-imports` and `import/no-relative-packages`.

### Renderer Process (UI Components)

**Component Usage Rules:**

To maintain UI consistency across the application, follow these strict component usage rules:

1. **Routes and Features** (`src/renderer/routes/` and `src/renderer/features/`):
   - MUST use only components from `src/renderer/components/`
   - DO NOT use raw HTML tags (e.g., `<div>`, `<button>`, `<input>`)
   - DO NOT use external library components directly (e.g., Material-UI components)
   - All UI elements should be wrapped in custom components from `@renderer/components/`

2. **Components** (`src/renderer/components/`):
   - CAN use raw HTML tags
   - CAN use external library components (e.g., Material-UI)
   - Should provide a consistent API for features and routes to use

**Example:**

```typescript
// ✅ Good - in routes/features
import TButton from '@renderer/components/form/button'
import TText from '@renderer/components/display/text'
import { TColumn } from '@renderer/components/layout/flex-box'

function MyFeature() {
  return (
    <TColumn>
      <TText>Hello</TText>
      <TButton onClick={handleClick}>Click me</TButton>
    </TColumn>
  )
}

// ❌ Bad - in routes/features
import { Button, Typography } from '@mui/material'

function MyFeature() {
  return (
    <div>
      <Typography>Hello</Typography>
      <Button onClick={handleClick}>Click me</Button>
    </div>
  )
}
```

### Rust + Slint 版（`ui/`、`crates/`）

tell は Rust + Slint に移植中（#224）。構成と手順は CONTRIBUTING.md の「Rust + Slint 版（移植中）」。
画面の部品の決まりは Electron 版と同じ:

1. **画面**（`ui/screens/`）:
   - 自前の部品（`ui/components/`）、テーマ（`ui/theme.slint`）、ほかの画面だけを import する
   - `std-widgets.slint` などの部品集を直接使わない。色は直接書かず `Theme` の値を使う
   - import の決まりは `crates/tell-app/src/ui_rules.rs` のテストで確かめている
2. **部品**（`ui/components/`）:
   - `std-widgets.slint` や Slint の要素（`Rectangle`、`Text` など）を使ってよい
   - 画面から使いやすい、そろった API にする

ロジックは、UI にも通信にも依存しないものを `crates/tell-core` に置き、テストを付ける。OS から取る値
（フォルダの場所など）は `crates/tell-app` で取り、引数で `tell-core` に渡す。

設定（`settings.json`）の読み書きは `SharedSettings`（`update` / `try_update` / `subscribe`）だけを
通す。画面や機能ごとに設定の写しを持って保存しない。詳しくは `docs/rules/rust-settings.md`。

### TypeScript Configuration

- `tsconfig.node.json` - Main and preload processes (Node.js environment)
- `tsconfig.web.json` - Renderer process (browser environment, React)
- Both configs use composite project references for faster builds

### IPC Communication

When adding IPC handlers:

1. Add handler in `src/main/index.ts` using `ipcMain.on()` or `ipcMain.handle()`
2. Expose API in `src/preload/index.ts` via `contextBridge.exposeInMainWorld()`
3. Add TypeScript types in `src/preload/index.d.ts`
4. Use in renderer via `window.electron` or `window.api`

### Build System

- Uses electron-vite for fast HMR and optimized builds
- Configuration in `electron.vite.config.ts`
- Main process uses externalizeDepsPlugin to exclude node_modules from bundle
- Renderer process uses Vite's React plugin with Fast Refresh

### Application Distribution

- Releases ship the Rust + Slint version only (#221). The Release workflow builds it, packages it
  with Velopack (`vpk pack`) and uploads it to GitHub Releases; the packaging scripts are in
  `packaging/` and the flow and artifacts are described in CONTRIBUTING.md ("Release Process",
  "Release Artifacts")
- The release version is `[workspace.package] version` in `Cargo.toml` (not `package.json`).
  Prepare Release bumps it with `.github/scripts/cargo-version.mjs`
- App ID / bundle ID: `net.noncore.tell`; Velopack `packId`: `tell`, channels `osx` / `win`
- Release asset names are defined once in `.github/scripts/release-state.mjs` (`releaseAssets`);
  the Release workflow checks them against the files `vpk` actually built before uploading
- The `vpk` version in `release.yml` (`VPK_VERSION`) must match the `velopack` crate in
  `Cargo.lock` (tests check that they match)
- electron-builder configuration (`electron-builder*.yml`) is only for local Electron builds until
  the Electron code is removed (#223)

### Database (Drizzle ORM + SQLite)

The application uses Drizzle ORM with SQLite for data persistence.

**Directory Structure:**

- `src/main/database/` - Database configuration and connection
- `src/main/database/schemas/` - Table schema definitions
- `src/main/database/migrations/` - Migration files (auto-generated)
- `src/main/repositories/` - Repository classes for data access

**Database Location:**

- Development: `./data/app.db`
- Production: User data directory (`app.getPath('userData')`)

**Workflow:**

1. Define schema in `src/main/database/schemas/`
2. Export schema from `src/main/database/schemas/index.ts`
3. Generate migration: `npm run db:generate`
4. Apply migration: `npm run db:push` (dev) or `npm run db:migrate` (prod)
5. Create Repository class in `src/main/repositories/` for data operations

See `src/main/database/README.md` and `src/main/repositories/README.md` for detailed usage.
