# Third-party checkouts

## Ponytail (optional hooks)

Cloud agents rely on `.cursor/rules/ponytail.mdc` + `.agents/skills/ponytail*`.
Hooks are an alternative to the rule (while the rule exists, hooks inject nothing).

If you want local Cursor hooks instead of / in addition to deleting the rule:

```bash
git clone --depth 1 https://github.com/DietrichGebert/ponytail.git third_party/ponytail
node third_party/ponytail/scripts/cursor-hooks.js install --project
```

Leave the clone at `third_party/ponytail` (or re-run install after moving it);
hooks.json commands point at that absolute path.
