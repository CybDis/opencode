# Bug: Seitenleiste springt beim Schließen eines Tabs nach oben

**Version:** OpenCode 2.5.0 (Desktop, macOS)
**Einstellungen:** Seitentabs, „Organize vertical sidebar“ = Customize, nach Projekt gruppiert

## Schritte

1. So viele Tabs öffnen, dass die Seitenleiste scrollt.
2. Nach unten scrollen.
3. Einen Tab mit X schließen.

**Erwartet:** Die Scrollposition bleibt.
**Tatsächlich:** Die Liste springt ganz nach oben.

## Ursache

`packages/app/src/shell/titlebar/sidebar-customized.tsx` (Aufruf von `props.children`):

```tsx
{props.children({ sections: sections(), tabFooter, tabLabel })}
```

Solid kompiliert das zu einem Effekt, der `sections()` liest. Jede Änderung ruft `children` erneut auf und erzeugt eine neue `TitlebarTabStrip` samt Scrollcontainer (`titlebar.tsx`, `tab-strip.tsx`). Der neue Container startet bei `scrollTop = 0`.

## Mögliche Lösung

`sections` als Getter übergeben, damit die Leiste bestehen bleibt:

```tsx
{props.children({
  get sections() {
    return sections()
  },
  tabFooter,
  tabLabel,
})}
```

Regressionstest (E2E): scrollen, Tab schließen, `scrollTop` bleibt gleich.

## Stand

Statisch und am Kompilat analysiert, noch nicht in der App nachgestellt. Gruppenköpfe und -füße werden auch mit dem Fix bei Planänderungen neu gebaut (möglicher Folgeschritt).
