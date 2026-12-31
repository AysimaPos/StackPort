# CLAUDE.md — StackPort

Bu dosya StackPort üzerinde çalışan Claude için ana kural setidir. Buradaki kurallar skill'lerin ve varsayılan davranışın üstündedir; kullanıcının sohbette verdiği açık talimat ise bu dosyanın üstündedir.

## 1. Proje nedir

StackPort, açık kaynaklı bir **macOS yerel geliştirme ortamı yöneticisidir**: Laravel, PHP ve statik projeleri yerelde `https://projem.test` gibi adreslerle çalıştırır. Hafiftir ve her şeyi tek klasörde tutar.

- Hedef: Apple Silicon Mac, macOS 14 ve üstü. Başka platform hedeflenmez.
- Yönetilen servisler: PHP-FPM (çoklu sürüm), Nginx, MySQL, phpMyAdmin, yerleşik DNS (`.test` alan adları), yerel SSL CA, Composer. Sonraki aşama: Redis, Mailpit.
- Her şey tek klasörde yaşar: **`/Applications/StackPort`** (binary'ler, config'ler, veriler, loglar, `www/`). Uygulama silinip bu klasör atıldığında servisler de gider.
- Uygulama tam ekran (maximized) açılır, menü çubuğunda (tray) yaşar, açılışta otomatik başlayabilir.
- **Root asla kullanılmaz.** Helper daemon yok, sudoers yok, pf yok. Tek ayrıcalıklı işlem `/etc/resolver/<tld>` dosyasını yazmaktır (tek seferlik `osascript ... with administrator privileges`).

Mimari kararların kaynağı: `docs/superpowers/specs/2026-09-16-stackport-design.md`. Bir şey spec ile çelişiyorsa önce spec'i güncelle, sonra kodu. Depo herkese açıktır: kişi adı, e-posta, ev klasörü yolu, sunucu adresi ve gerçek proje adı hiçbir dosyaya yazılmaz; örneklerde `acmestore.test`, `shop.test` gibi uydurma adlar kullanılır.

## 2. Teknoloji yığını (sabit)

| Katman | Seçim | Not |
|---|---|---|
| Masaüstü kabuk | **Tauri 2.x** (`tauri = "2"`) | Asla `3.0.0-alpha` / `@next` kullanma. |
| Backend | **Rust** (stable), tokio | Süreç yönetimi için `tokio::process`; `tauri-plugin-shell` daemon'lar için kullanılmaz. |
| Frontend | **React 19 + TypeScript + Vite** | Paket yöneticisi **pnpm**. |
| Durum | zustand | Tauri event'leri store'lara akar. |
| Stil | **CSS Modules + tasarım token'ları** (`src/styles/tokens.css`) | Tailwind yok, inline style yok, CSS-in-JS yok. |
| Editör | CodeMirror 6 (`legacy-modes`: nginx, properties) | php.ini / nginx.conf / my.cnf düzenleme. |
| Şablonlama (Rust) | minijinja | nginx.conf, vhost, php-fpm.conf, my.cnf, php.ini şablonları. |
| Sertifika | rcgen (ECDSA P-256) | CA 10 yıl, site sertifikası 398 gün, SAN + EKU serverAuth zorunlu. |
| DNS | simple-dns + tokio UDP/TCP | `127.0.0.1:35353`, tüm `*.test` → 127.0.0.1. |
| İndirme | reqwest (native-tls) + sha2 | Her arşiv `manifest.json`'daki sha256 ile doğrulanır. |
| Test | Rust `cargo test`; Vitest + Testing Library + `mockIPC` | Gerçek binary gerektiren testler `#[ignore]` + `STACKPORT_IT=1`. |
| Tauri plugin'leri | autostart, dialog, opener, log, notification, process, single-instance, window-state | Yeni plugin eklemek gerekçe ister. |

## 3. Çalışma disiplini (kullanıcının kuralları)

1. **Commit ve push yasaktır** — kullanıcı açıkça onay vermeden asla `git commit` / `git push` çalıştırma. İş bitince "commit için onay istiyorum" de ve bekle.
2. **Başlamadan önce flow trace:** istenen işi projedeki gerçek akışta (UI → command → core → dosya sistemi / süreç) uçtan uca izle. Proje pattern'lerine ve spec'e uygunluğunu düşün. Uygulamadan önce hem kullanıcı senaryolarını hem kod sağlığını düşün: oluşabilecek mantık hataları, yarış durumları, dolu port, eksik izin, kesilen indirme, yetim süreç, bozuk config, boş şifre gibi kenar durumlar için önceden çözüm üret.
3. **Skill'ler zorunludur:** yeni özellik/davranış → `superpowers:brainstorming`; plan → `superpowers:writing-plans`; uygulama → `superpowers:executing-plans` veya `superpowers:subagent-driven-development`; her kod → `superpowers:test-driven-development`; hata → `superpowers:systematic-debugging`; bitirmeden → `superpowers:verification-before-completion`; UI işi → `frontend-design:frontend-design`. Bir skill'in uygulanma ihtimali %1 bile olsa çağır.
4. **İş bitince Türkçe, kısa ve doğal dille özet ver:** nasıl çözdüğün, nelerin etkilendiği (dosyalar, servisler, config'ler) ve uyarılar. Kanıtsız "çalışıyor" deme; çalıştırdığın doğrulama komutunun sonucunu söyle.
5. Kullanıcıya Türkçe yaz; kod, dosya adı, komut ve teknik terimler İngilizce kalır. Kod içi yorumlar ve commit mesajları İngilizce.
6. Yıkıcı işlemler (dosya/klasör silme, keychain değişikliği, `/etc` yazımı, kullanıcı projesinin `.env` dosyasına dokunma, başka araçların kalıntılarını temizleme) için önce onay al.

## 4. Kod mimarisi kuralları

### 4.1 Katmanlar (MVC eşlemesi)

```
src-tauri/src/
  main.rs, lib.rs        # sadece kurulum: plugin'ler, tray, state, command kaydı
  commands/              # Controller: ince IPC katmanı; iş mantığı içermez, core'u çağırır
  core/                  # paths, config, errors, events, state — ortak altyapı
  services/              # Model: Service trait + php, nginx, mysql, phpmyadmin, composer, dns
  installer/             # manifest, download, verify, extract, build (nginx kaynaktan), steps
  process/               # supervisor, child spawn, pidfile, ports, signals, orphan adoption
  sites/                 # site modeli, sites.json, Laravel algılama, doctor, izinler
  nginx/  ssl/  dns/     # config üretimi, CA/sertifika, DNS sunucusu
  privileged/            # osascript admin runner (tek yer)
  shell/                 # PATH entegrasyonu, bin/ shim'leri
  tray/                  # menü çubuğu
src-tauri/resources/templates/   # *.j2 şablonlar, php.ini, my.cnf, php-fpm.conf, config.inc.php, manifest.json
src/
  app/                   # App, router, providers
  components/            # yeniden kullanılabilir UI parçaları (Button, Card, Badge, Table, Modal, Editor…)
  features/<alan>/       # View: dashboard, setup, services, sites, php, mysql, nginx, ssl, dns, logs, settings
  stores/                # zustand store'ları (Controller tarafı)
  lib/ipc.ts             # Tek tipli invoke/listen sarmalayıcı — bileşende doğrudan invoke() yasak
  i18n/tr.ts, en.ts      # Tüm UI metinleri; TSX içinde sabit kullanıcı metni yazma
  styles/                # tokens.css, global.css; bileşen stilleri yanlarında *.module.css
  types/                 # Rust DTO'larının TS karşılıkları (serde camelCase ile birebir)
```

- Model = Rust `core/`, `services/`, `sites/` (durum ve iş kuralları). View = React `features/`, `components/`. Controller = `commands/` + `stores/`.
- Bir dosya bir sorumluluk taşır; ~300 satırı geçen dosya bölünür.

### 4.2 Tek dosya = tek dil (modülerlik)

- `.rs` dosyasında sadece Rust; `.tsx`/`.ts` dosyasında sadece TypeScript. TSX içinde `<style>`, `style={{}}` ve CSS string'i yazılmaz; stil `*.module.css` dosyasındadır. Tek istisna: çalışma zamanında hesaplanan değerler (örn. `ProgressBar` dolgu genişliği `style={{ width }}`) — başka inline stil yok.
- Nginx/PHP/MySQL config'leri Rust string'i olarak gömülmez; `resources/templates/` altındaki ayrı dosyalardır ve `include_str!` ile yüklenir.
- Shell komutları `.sh` dosyası olarak `resources/scripts/` altında durur; Rust içinde çok satırlı shell metni yazılmaz.
- SQL, AppleScript, plist gibi yabancı diller de kendi dosyalarında tutulur.

### 4.3 Rust kuralları

- Hatalar: `core/errors.rs` içindeki `AppError` (thiserror) → frontend'e `{ kind, message, hint?, details? }` olarak serileşir. `message` ve `hint` kullanıcıya gösterilir ve **iki dilde** yazılır: `msg!("Türkçe", "English")` (`core/text.rs`); ekrana seçili dildeki hâli gider. Aynı kural iş başlıkları ve satırları, servis notları, Doctor bulguları ve üretilen dosyaların yorumları (`.j2` içinde `t("Türkçe", "English")`) için de geçerlidir; tek dilli cümleyi `core/text_guard_tests.rs` yakalar. Kod hiçbir yerde mesaj metnine bakarak karar vermez, `kind` kullanır. `log::*` satırları İngilizcedir; `details` ham komut çıktısı olabilir. Üretim kodunda `unwrap()`/`expect()`/`panic!` yok; `anyhow` sadece testlerde.
- Async: Tauri command'ları `async` ve `Result<T, AppError>` döner. `std::sync::Mutex` sadece `.await` içermeyen kısa bölümlerde; await üzerinden tutulan kilit `tokio::sync::RwLock`. Command içinde `block_on` yok. Uzun işler (indirme, derleme, MySQL init) `tauri::async_runtime::spawn` ile arka planda çalışır ve ilerlemeyi event/Channel ile bildirir.
- Dosya yazımı atomiktir (temp dosya + rename). Kullanıcı tarafından düzenlenebilen her config kaydında: yedek (`*.bak-<timestamp>`, son 5), doğrulama (`nginx -t`, `mysqld --validate-config`, `php -n -c <ini> -r 'exit(0);'`), sonra uygula, sonra reload/restart.
- Süreçler: her servis kendi process group'unda (`process_group(0)`), foreground modunda (`daemon off;`, `-F`), stdout/stderr `logs/` altına yönlendirilmiş. pid dosyaları `run/` altında. Uygulama açılışında pid dosyalarından yetim süreçler bulunur (exe yolu doğrulanarak) ve devralınır ya da nazikçe durdurulur. Kapanışta tüm servisler sırayla ve zaman aşımıyla durdurulur (nginx/php-fpm SIGQUIT, mysqld SIGTERM ≤ 60 s).
- Ağ: nginx `listen 80;` / `listen 443 ssl;` biçiminde (adres yazılmaz — `127.0.0.1:80` root ister). `http` bloğunda `allow 127.0.0.0/8; allow ::1; deny all;`. MySQL `bind-address=127.0.0.1`. DNS ve tüm soketler yalnızca loopback.
- Shell'e string birleştirerek komut kurma yok; her zaman argüman dizisi. Kullanıcıdan gelen alan adı/TLD/yol regex ile doğrulanır; yollar StackPort kökü dışına çıkamaz (`..` ve symlink kontrolü).
- İndirilen her arşiv `manifest.json`'daki sha256 ile doğrulanmadan açılmaz; arşiv açılırken `..` içeren girdiler reddedilir.
- Loglama `log` makroları + `tauri-plugin-log` (dosya + webview). Servislerin kendi logları `logs/<servis>/`.

### 4.4 Frontend kuralları

- Fonksiyon bileşenleri, hook'lar; sınıf bileşeni yok. Her `features/<alan>` klasörü kendi bileşenlerini, store bağlantısını ve `*.module.css` dosyalarını taşır.
- Backend ile konuşma yalnızca `src/lib/ipc.ts` üzerinden; her command için tipli bir fonksiyon, her event için `onX` aboneliği. Rust DTO değişince `src/types/` güncellenir.
- UI metinleri `src/i18n/tr.ts` (varsayılan) ve `en.ts` içinde; bileşende `t('services.start')` kullanılır.
- Erişilebilirlik: tüm etkileşimli öğeler klavye ile kullanılabilir, `aria-*` etiketli; renk tek başına durum taşımaz (ikon/metin eşlik eder).
- Tema: `prefers-color-scheme` + kullanıcı seçimi; renkler yalnızca token'lardan gelir.
- Tehlikeli işlemler (servis kaldırma, veri silme, şifre değiştirme) onay modalı ister ve sonucu toast ile bildirir.

## 5. Komutlar

```bash
pnpm install                       # bağımlılıklar
pnpm tauri dev                     # geliştirme (unbundled; tray/autostart/bildirim davranışı bundle'da test edilir)
pnpm tauri build --debug           # .app üret: src-tauri/target/debug/bundle/macos/StackPort.app
pnpm dmg                           # dağıtılacak .app + DMG: derleyen Mac'in yolları silinir, paket ad-hoc mühürlenir (scripts/build-release.sh)
pnpm typecheck && pnpm lint        # tsc --noEmit, eslint
pnpm test                          # vitest
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo fmt --manifest-path src-tauri/Cargo.toml --check
STACKPORT_IT=1 cargo test --manifest-path src-tauri/Cargo.toml -- --ignored   # gerçek binary'lerle entegrasyon
```

## 6. Test kuralları

- TDD: önce başarısız test, sonra en küçük kod, sonra refactor. Test olmadan davranış eklenmez.
- Rust: saf mantık (şablon üretimi, ini/cnf düzenleme, manifest, DNS paket kodlama, pidfile, yol düzeni, sertifika) birim testli; süreç/indirme testleri temp kök dizinde çalışır, gerçek servisler `#[ignore]`.
- Frontend: store ve bileşen testleri `mockIPC` ile; görsel doğrulama `pnpm tauri dev` ile elle yapılır ve özetle raporlanır.
- Her özellik için en az: mutlu yol + hata yolu + bir kenar durumu (dolu port, izin yok, dosya yok, kesilen indirme, eski/yetim süreç, geçersiz config, boş şifre).

## 7. Tamamlanma tanımı

Bir iş "bitti" demek için: `typecheck`, `lint`, `test`, `clippy`, `fmt` temiz; ilgili akış `pnpm tauri dev` ile elle doğrulanmış; spec/plan güncel; Türkçe özet verilmiş; commit için onay istenmiş.

## 8. Bilinen platform gerçekleri (yeniden keşfetme)

- macOS'ta 1024 altındaki portlara yalnızca wildcard (`0.0.0.0`/`[::]`) bind kullanıcı olarak yapılabilir; `127.0.0.1:80` EACCES verir. Bu yüzden root'suz nginx mümkündür.
- `*.localhost` sistem çözümleyicisi tarafından 127.0.0.1'e çözülür; `.test` için `/etc/resolver/test` (`nameserver 127.0.0.1`, `port 35353`) gerekir.
- Firefox için keychain'e güvenilen CA yetmez; `defaults write ~/Library/Preferences/org.mozilla.firefox` ile `Certificates.Install` policy'si uygulanır. Safari/Chrome login keychain'e güvenir.
- Ad-hoc imzalı build'lerde TCC izinleri her derlemede sıfırlanır (cdhash). Site klasörleri `/Applications/StackPort/www` altında olduğu için normalde TCC'ye takılmaz.
- macOS 26.5+ AMFI: `codesign` ile imzalanmış büyük binary'ler 16 KB sayfa yüzünden "killed" olabilir → `--pagesize=4096`. İmzasız (ad-hoc linker) build'ler etkilenmez.
- `tauri dev` unbundled çalışır: bildirimler, `Info.plist` (`LSUIElement`), autostart kaydı bundle'da doğrulanır; autostart `cfg!(debug_assertions)` ile debug'da kapalıdır.
