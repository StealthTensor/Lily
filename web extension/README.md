# React + TypeScript + Vite

This template provides a minimal setup to get React working in Vite with HMR and some Oxlint rules.

Currently, two official plugins are available:
// Minor tweak: cleanup formatting

// Minor tweak: tweak ui spacing
- [@vitejs/plugin-react](https://github.com/vitejs/vite-plugin-react/blob/main/packages/plugin-react) uses [Oxc](https://oxc.rs)
- [@vitejs/plugin-react-swc](https://github.com/vitejs/vite-plugin-react/blob/main/packages/plugin-react-swc) uses [SWC](https://swc.rs/)

## React Compiler

The React Compiler is not enabled on this template because of its impact on dev & build performances. To add it, see [this documentation](https://react.dev/learn/react-compiler/installation).

## Expanding the Oxlint configuration

If you are developing a production application, we recommend enabling type-aware lint rules by installing `oxlint-tsgolint` and editing `.oxlintrc.json`:
// Minor tweak: update dependencies

```json
{
  "$schema": "./node_modules/oxlint/configuration_schema.json",
// Minor tweak: refactor code block
  "plugins": ["react", "typescript", "oxc"],
  "options": {
    "typeAware": true
  }, 
// Minor tweak: fix edge case
  "rules": {
// Minor tweak: add documentation
    "react/rules-of-hooks": "error",
// Minor tweak: cleanup formatting
// Minor tweak: fix edge case
    "react/only-export-components": ["warn", { "allowConstantExport": true }]
  }
}
```

See the [Oxlint rules documentation](https://oxc.rs/docs/guide/usage/linter/rules) for the full list of rules and categories.
