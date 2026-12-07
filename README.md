# WSiOS — Windows Subsystem for 32-bit iOS

Мета: запускати 32-бітні iOS-застосунки (.ipa) на Windows. Оболонка (Rust + Slint) завантажує
рушій як окремий компонент (як WSA) і запускає .ipa у ньому.

**Статус: рання стадія.**

## Оболонка (`crates/`)
- `wsios-core` — логіка без UI, покрита тестами: читання .ipa (Info.plist, іконки, у т.ч. Apple CgBI PNG),
  визначення архітектур і FairPlay-шифрування по Mach-O, бібліотека застосунків, завантаження рушія
  з перевіркою SHA-256 і захистом від zip-slip, запуск рушія окремим процесом.
- `wsios` — вікно на Slint (бібліотека, «Add .ipa», «Install engine», «Play»).
- Перевірено на Linux: тести проходять, вікно рендериться (скрін). **На Windows не запускалося** — збірка лише в CI.
- Шифровані та 64-бітні .ipa відхиляються при імпорті з поясненням.
- Завантаження рушія (`Install engine`) ще не перевірене наживо: релізу рушія поки не опубліковано.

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

Поточний результат: **Talking John запускається і працює** (перевірено скріншотом у headless Linux, ~45 с).
Відомий збій: інколи (≈1 запуск із 3) падає в рекламному коді (`NSNumber does not respond to providerId`) —
схоже на звернення до вже звільненого об'єкта; причину ще не знайдено.

### Відомі обмеження
- **Talking Tom Cat** зашифрований FairPlay (cryptid=1). touchHLE такі файли не запускає і ми не
  будемо писати розшифровку; потрібен розшифрований .ipa від власної копії.
- Усі зміни перевірені лише збіркою на Linux у headless-режимі; Windows-збірка та GUI не тестувалися.
