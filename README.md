# WSiOS — Windows Subsystem for 32-bit iOS

Мета: запускати 32-бітні iOS-застосунки (.ipa) на Windows. Оболонка (Rust + Slint) завантажує
рушій як окремий компонент (як WSA) і запускає .ipa у ньому.

**Статус: рання стадія.** Оболонки ще немає. Є лише набір патчів для рушія.

## engine/
Рушій — [touchHLE](https://github.com/touchHLE/touchHLE) (MPL-2.0) + наші патчі `engine/patches/*.patch`
(накладаються на коміт `ca1de89`: `git am engine/patches/*.patch`).

> ⚠️ Патчі написані за допомогою ШІ. Upstream touchHLE забороняє AI-генеровані внески
> і вимагає clean-room, тому вони **не призначені для upstream** — лише для цього форку.
> Патчі не містять і не використовують код Apple; недостатньо перевірені на коректність.

### Що вже пропатчено (під Talking John / Talking Bacteria)
freopen · printf `%z %t %j %L` · CC_SHA1 · sysctl · NSError** · NSBundle · NSString getBytes ·
CFURL percent-escapes · AudioFormat/AudioSession · інертний iAd · реальний `conformsToProtocol:` ·
UIWebView-заглушки та ін.

Поточний результат: Talking John доходить до головного циклу, далі падає в рекламному коді
(`NSNumber does not respond to providerId`) — ще не розібрано.

### Відомі обмеження
- **Talking Tom Cat** зашифрований FairPlay (cryptid=1). touchHLE такі файли не запускає і ми не
  будемо писати розшифровку; потрібен розшифрований .ipa від власної копії.
- Усі зміни перевірені лише збіркою на Linux у headless-режимі; Windows-збірка та GUI не тестувалися.
