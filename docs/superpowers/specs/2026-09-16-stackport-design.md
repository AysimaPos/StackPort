# StackPort — Tasarım Belgesi

Tarih: 2026-09-16 · Son güncelleme: 2026-12-31

## 1. Amaç

StackPort, Apple Silicon Mac'lerde Laravel, PHP ve statik projeleri yerelde `https://acmestore.test` gibi adreslerle çalıştırmak için yazılan, hafif ve tek klasörlü bir **yerel geliştirme ortamı yöneticisidir**. Root helper daemon'ı, Homebrew bağımlılığı ve dağınık dosya yerleşimi yoktur.

### 1.1 Kapsam (v1)

- Servisler: **PHP-FPM** (8.2 / 8.3 / 8.4 / 8.5, aynı anda birden fazla sürüm), **Nginx**, **MySQL** (8.4 LTS varsayılan; 9.7 LTS ve 26.x seçilebilir), **phpMyAdmin**, **yerleşik DNS** (`.test`), **yerel SSL CA**.
- Araçlar: **Composer**, **Node.js LTS** (Laravel Vite için; gömülü manifestte 24.24.0 LTS'e sabitlendi — `bin/npm`, `bin/npx`, `bin/corepack` arşivdeki `#!/usr/bin/env node` sembolik bağları yerine doğrudan `node <cli>.js` çağırır), curl CA paketi (PHP openssl/curl için).
- Site yönetimi: klasör seç → Laravel algıla → domain ver → SSL → tek tıkla tarayıcıda aç; Laravel "doctor" (izinler, `.env`, `APP_KEY`, `vendor`, DB ayarları).
- Tüm servis ayarları arayüzden: php.ini, php-fpm havuzu, nginx.conf, site vhost'ları, my.cnf, MySQL root şifresi, portlar, TLD'ler.
- Servis yaşam döngüsü: kur / kaldır / başlat / durdur / yeniden başlat / reload; uygulama açılışında otomatik başlatma; menü çubuğu (tray) menüsü; oturum açılışında otomatik çalışma.
- Loglar: nginx, php-fpm, mysql, laravel.log canlı izleme.
- Sistem "doctor": port çakışması, DNS, CA güveni, PATH, yetim süreçler, eski araç kalıntıları.
- Temiz kaldırma.

### 1.2 Sonraki aşama (v1'e dahil değil, mimari izin verir)

Mailpit, Redis, `composer create-project` ile yeni Laravel projesi oluşturma, Xdebug (kendi static-php derlemesi gerektirir), `/etc/hosts` yedek modu, servis sürüm yükseltme sihirbazı.

### 1.3 Kapsam dışı

Windows/Linux, Apache, MariaDB/PostgreSQL, Docker, uygulamanın kendi otomatik güncellemesi, dış ağa yayın, çok kullanıcılı kullanım, Developer ID imzası ve notarization. Dağıtılan paket ad-hoc mühürlenir: mühürsüz bir kopyayı macOS "hasarlı" sayar, mühürlüsüne ise kullanıcı Sistem Ayarları'ndan izin verebilir. Derleyen Mac'in klasör yolları programa yazılmaz (`scripts/build-release.sh`).

## 2. Araştırma özeti ve kritik kararlar

### 2.1 Tasarım ilkeleri

- Tek kök klasör: paketler, ayarlar, veriler, loglar ve projeler bir arada durur, klasör silinince hepsi gider.
- Paket başına `services/<ad>/<sürüm>` yerleşimi, PHP serisi başına ayrı php-fpm soketi, site başına PHP sürümü.
- Süreçler uygulamanın alt süreçleridir (`daemon off;`, `-F`), pid dosyalarıyla izlenir.
- Laravel algılanınca `public/` kök olur; nginx ayarı `nginx -t` geçmeden uygulanmaz.
- Terminal komutları shim'lerle verilir, `~/.zshrc` içinde işaretli tek bir blok tutulur.
- Root ile çalışan servis, sudoers satırı ve `/etc/hosts` düzenlemesi yoktur.

### 2.2 macOS'ta doğrulanan gerçekler

- macOS'ta 1024 altı portlara **wildcard adresle** (`0.0.0.0` / `[::]`) kullanıcı olarak bind yapılabiliyor; `127.0.0.1:80` EACCES veriyor (XNU `in_pcbbind`, Mojave'den beri). Nginx `listen 80;` yazınca root gerekmez. **Bu, tüm yetki modelini belirler: root helper yok.**
- `*.localhost` sistem çözümleyicisiyle 127.0.0.1/::1'e çözülüyor. `.test` için `/etc/resolver/test` (`nameserver 127.0.0.1`, `port 35353`) gerekiyor; `resolver(5)` `port` anahtarını destekliyor. Bu dosya tek seferlik admin şifresi ister.
- `security add-trusted-cert -r trustRoot -p ssl -k login.keychain-db` root değil, kullanıcı şifresi diyaloğu ister. Safari/Chrome buna güvenir. Firefox kendi sertifika deposunu kullandığı için ona policy (`defaults write ~/Library/Preferences/org.mozilla.firefox`) ile CA tanıtılır.
- Nginx kaynaktan derlendiği için Xcode Command Line Tools gerekir (clang, make, perl).

### 2.3 Ana kararlar ve değerlendirilen alternatifler

| Konu | Karar | Alternatifler ve neden reddedildi |
|---|---|---|
| Masaüstü çatısı | **Tauri 2 + Rust + React/TS** | Electron: ağır. Swift/SwiftUI: arayüz web katmanıyla yazılıyor, Rust'ın süreç/ağ ekosistemi daha güçlü. |
| 80/443 portları | **Nginx kullanıcı olarak, `listen 80;` + `listen [::]:80;`**, `http` bloğunda `allow 127.0.0.0/8; allow ::1; deny all;` | sudoers + root nginx: kullanıcı yazabilen config ile root çalışan süreç = root eşdeğeri. pf yönlendirme 8080→80: pf "API değil", VPN uygulamaları kuralları silebilir. launchd socket activation: doğrulanmamış, root plist. SMAppService helper: ad-hoc imzayla çalışmaz. |
| Süreç modeli | **Uygulamanın alt süreçleri** (kendi process group'unda, foreground) + pid dosyaları + yetim devralma | launchd LaunchAgent'lar: klasör dışına plist bırakır, durum takibi dolaylı; "uygulamayı kapatınca servisler kapanır" beklentisiyle uyumlu olan alt süreç modeli. |
| PHP kaynağı | **static-php-cli v3 "bulk"** (`dl.static-php.dev/v3/php-bin/bulk/php-<ver>-{cli,fpm}-macos-aarch64.tar.gz`); 60+ eklenti dahil (pdo_mysql, mysqli, intl, gd, imagick, redis, opcache, sodium…) | Homebrew bottle taşıma: 30+ dylib bağımlılığı. NativePHP php-bin: mysql eklentileri yok. "common" seti: mysqli/opcache/intl yok. |
| Nginx kaynağı | **Kaynaktan derleme** (nginx stable + pcre2 + zlib + OpenSSL 3.5 LTS, tamamen statik; ~5 dk, tek seferlik) | Hazır statik nginx'ler: jirutka Homebrew pcre2'ye bağlı; ötekiler güncel değil. Homebrew bottle: Homebrew'a bağımlı. |
| MySQL kaynağı | **Oracle resmi macOS arm64 tar.gz** (`cdn.mysql.com/Downloads/MySQL-8.4/mysql-8.4.13-macos15-arm64.tar.gz`); Developer ID imzalı, `@loader_path` ile taşınabilir | MariaDB: resmi macOS binary'si yok. Homebrew: bağımlılık. |
| Alan adı çözümleme | **Yerleşik DNS (Rust, 127.0.0.1:35353 UDP+TCP) + `/etc/resolver/<tld>`**; wildcard `*.site.test` bedava | `/etc/hosts`: her sitede admin şifresi, wildcard yok. dnsmasq: ek binary, port 53 root. |
| SSL | **rcgen ile yerel CA** (ECDSA P-256, 10 yıl) + site başına 398 günlük sertifika (SAN: domain, `*.domain`, 127.0.0.1; EKU serverAuth); login keychain'e güven; Firefox policy | mkcert: ek binary, Firefox için NSS certutil ister. System keychain: sudo ister. |
| Kök klasör | **`/Applications/StackPort`** varsayılan (admin grubu yazabilir, sudo gerekmez; kullanıcının istediği yer); sihirbazda değiştirilebilir | `~/Library/Application Support`: kullanıcı görünür klasör istedi. `~/Documents`: iCloud/TCC riski. |
| Frontend stil | **CSS Modules + token'lar** | Tailwind: TSX içinde stil dili karışır (kullanıcının "tek dosya tek dil" kuralı). |
| UI dili | **Türkçe varsayılan**, `en` sözlüğü hazır | — |
| MySQL root şifresi | **Varsayılan boş** (Laravel `.env` varsayılanıyla uyumlu), arayüzden değiştirilebilir; şifre boşken phpMyAdmin otomatik giriş yapar (`auth_type=config` + `AllowNoPassword`), şifre belirlenince phpMyAdmin kendi giriş formunu gösterir (`auth_type=cookie`) ve şifre `config.inc.php`'ye yazılmaz (kullanıcı kararı, 2026-09-17) | `root/root` (MAMP/FlyEnv): Laravel varsayılanıyla uyumsuz. |

## 3. Kullanıcı deneyimi

### 3.1 Uygulama davranışı

- Açılış: pencere **maximized** (ekranı kaplar; macOS "tam ekran Space" değil — ayarlardan seçilebilir), sol kenar çubuğu navigasyon.
- Pencere kapatılınca uygulama kapanmaz, menü çubuğunda yaşar; Dock simgesi yalnızca pencere görünürken.
- Menü çubuğu simgesi durum gösterir (tümü çalışıyor / kısmi / durmuş). Menünün ilk satırı **ipucu cümlesinin kendisidir** (`status_line`): "StackPort — N/M servis çalışıyor", kurulum eksikse "StackPort — Kurulum tamamlanmadı", çıkışta "StackPort — Durduruluyor…". Servis satırları durum **biçimiyle** başlar (● / ◐ / ○ / ✕) ve kelimeyi de taşır (renk tek başına durum taşımaz), ardından Başlat/Durdur/Yeniden Başlat/Reload alt menüsü gelir; sonra Tümünü Başlat/Durdur, Siteler (tarayıcıda aç), **phpMyAdmin'i Aç**, StackPort'u Aç, altında salt-bilgi "Sürüm &lt;sürüm&gt;" satırı, ve Çık (servisleri durdurur).
- Oturum açılışında otomatik çalışma: LaunchAgent (`--hidden` ile gizli başlar). Hangi servislerin StackPort açılınca başlayacağı servis başına ayardır (sihirbazda ve Ayarlar'da sorulur).
- Çıkış: tüm servisler sırayla ve zaman aşımıyla durdurulur; MySQL'in kapanması sürerken tray "Durduruluyor…" gösterir.
- Plan 06 kararları: menü çubuğu simgesi **tek renkli şablon (template) görseldir**, bu yüzden üç durum renkle değil biçimle ayrılır (dolu disk / yarı dolu halka / boş halka). StackPort **kendi macOS uygulama menüsünü** kurar; "Çık" (ve Cmd-Q) tepsi menüsündekiyle aynı çıkış yolundan geçer — macOS'un hazır Quit öğesi süreci araya girilemeyen bir olayla sonlandırdığı için tauri'nin varsayılan menüsü kapatılır (`enable_macos_default_menu(false)`). Tepsi ve uygulama menüleri yereldir, arayüzün `t()` tablosunu kullanamaz: `tray/labels.rs` içindeki **iki dilli tablo** `language` ayarını izler ve `settings:changed` ile yeniden kurulur. Çıkış önce pencereyi gizler, tepside devre dışı bir menüyle "Durduruluyor…" gösterir, servisler durunca kapanır. Beklenmedik bir servis hatası **tek** bir macOS bildirimi üretir: servis başına en çok beş dakikada bir ve yalnızca ana pencere gizliyken (görünen bir hata zaten kart ve toast'tur).

**Uygulandığı hâli (Plan 06):**

- **Tek çıkış yolu.** Tepsideki "Çık", uygulama menüsündeki "StackPort'tan Çık" ve Cmd-Q aynı `app::quit::request_quit` yolundan geçer (ruling P1); Dock'tan çıkış ve oturum kapatma gibi araya girilemeyen yollar için `RunEvent::Exit` kolu bir emniyet ağıdır. Süre bütçesi tektir: `shutdown_budget` = çalışan servislerin durdurma bütçeleri toplamı + DNS payı + pay marjı; `stop_all` bu toplamdan DNS payı düşülmüş kadarını alır (taban 5 sn), DNS 5 sn alır, ikisi birlikte toplamı asla aşmaz (Task 9/10 kararı Q2). Çıkış önce pencereyi gizler, tepsiye "Durduruluyor…" menüsünü **eşzamanlı** (debounce'suz) boyar, sonra durdurur; çıkış bayrağı kalktıktan sonra hiçbir yeniden boyama araya giremez.
- **Bildirimler.** Yalnızca pencere gizliyken ve çıkış sürmüyorken; servis başına 5 dakikalık bekleme (`app/notify.rs`'deki `COOLDOWN`), reddedilen bir çağrı damgayı tazelemez. Pencere yoklaması **tembeldir**: önce çıkış bayrağı ve hata koşulu bakılır, ana iş parçacığına ancak gerçekten bildirim yazılacaksa gidilir (yoksa oturum kapanırken emitör iş parçacığı kilitlenebiliyordu). Metin nötr seçildi: `Failed` bir başlatma hatası da olabildiği için "{Servis} durdu" yerine "{Servis} **çalışmıyor**" yazılır.
- **Yerel menüler dili izler.** `tray/labels.rs` iki dilli tablodur (`LabelKey`); hem tepsi menüsü hem macOS uygulama menüsü hem de bildirim metinleri buradan gelir ve `settings:changed` ile yeniden kurulur (ruling P1 — sürükleyicinin Türkçe sabitleri reddedildi). Menü **kimlikleri** dilden bağımsızdır (`svc:<id>:start|stop|restart|reload`, `site:<id>`, `all:start`, `all:stop`, `pma`, `open`, `quit`), bu yüzden dil değişimi tıklamaların anlamını değiştirmez.
- **Siteler alt menüsü.** Liste `sites::store::load` ile okunur ve bir `sites_error` bayrağı taşır (ruling P2). macOS'ta devre dışı bir alt menünün içi okunamadığı için, site yokken ya da `sites.json` okunamazken alt menü değil **devre dışı tek bir satır** çıkar: "Siteler — site yok" / "Siteler — liste okunamadı" (İngilizcede "Sites — no sites" / "Sites — the list is unreadable").
- **Pencere modları.** Üç mod da geometrinin tamamını kurar (`set_fullscreen(false)` + `maximize()` / `set_fullscreen(true)` / tam ekrandan çık + `unmaximize()`), çünkü yalnızca tam ekranı bırakan bir `Normal` maximized penceredeki hiçbir şeyi değiştirmiyordu. Pencere durumu eklentisi yalnızca BOYUT|KONUM geri yükler (ruling P1). Dock simgesine tıklama (`RunEvent::Reopen`) pencereyi geri getirir (Task 9/10 kararı Q4).
- **İlk görünüm ve tema (2026-12-31).** Pencere `tauri.conf.json`'da `maximized` değildir: macOS'ta `zoom:` aç/kapa düğmesidir, config ile `window.rs` art arda büyütünce pencere küçük açılıyordu. Modu yalnızca `app/window.rs` uygular; pencere gizliyken, sayfa yüklendikten sonra (en geç 3 sn) gösterilir. Ayar değişince mod yalnızca kendisi değiştiyse yeniden uygulanır. Seçilen tema yerel pencereye de verilir (`set_theme`); yoksa açılır listeler, dosya pencereleri ve açılış zemini Mac'in temasında kalır.
- **Onay soruları.** Tek yol `askUser` (`src/stores/confirm.ts`) + `ConfirmHost`'tur. `window.confirm`/`alert`/`prompt` yasaktır (ESLint): `tauri-plugin-dialog` gerçek pencerede `confirm`'i async fonksiyonla değiştirir, dönen Promise hep doğru sayılır ve işlem sorulmadan yapılır.
- **Adlar.** Backend servis ve paket adını tek dilde (Türkçe) gönderir. Açıklama niteliğindeki adlar (`dns`, `cacert`) ekranda `displayName` (`src/lib/names.ts`), menü çubuğu ve bildirimlerde `service_name` (`tray/labels.rs`) ile seçilen dile çevrilir; ürün adları olduğu gibi kalır.
- **Dil (2026-12-31).** İlk kurulumda Mac'in dil sırasında önce gelen seçilir: Türkçe ya da İngilizce, ikisi de yoksa İngilizce (`lang::system`). Seçilen dil her şeyi kapsar. Backend cümleleri `Text` olarak iki dilde taşır (`core/text.rs`, `msg!`) ve arayüze gönderilirken seçili dile çevirir; bu yüzden dil değişince ekrandaki iş kayıtları, servis notları ve Doctor raporu `rewordStores` (`src/stores/reword.ts`) ile yeniden istenir. Dili `ConfigStore` yükleme ve kayıtta `core/lang.rs`'e bildirir. Üretilen dosyalar (nginx config'leri, karşılama sayfası) dil değişince `configure_all` ile yeniden yazılır (`settings/apply.rs::reword`). Kullanıcının sayılan dosyalarda (`php.ini`, `php-fpm.conf`, `my.cnf`, `custom/http.conf`, `<id>.custom/README.txt`) yalnızca StackPort'un yazdığı ve birebir duran açıklama satırları değişir (`services/wording.rs`); dosyanın tarihi korunur, yoksa `my.cnf` yüzünden "MySQL'i yeniden başlat" uyarısı çıkardı. macOS'un kendi eklediği menü satırları ve dosya seçme penceresi, `Info.plist`'teki `CFBundleLocalizations` ile açılışta bildirilen dile (`app/locale.rs`) uyar; macOS bunu çalışırken değiştirtmediği için dil değişikliğini bir sonraki açılışta izler ve Ayarlar bunu söyler. Kabuk dosyasındaki (`.zshrc`) PATH bloğu, komut çıktıları ve log dosyaları çevrilmez.
- **Tarihler.** Backend RFC 3339 gönderir; ekranda yalnızca `formatDate`/`formatDateTime` (`src/lib/format.ts`) ile, uygulamanın dilinde yazılır. Test verileri de backend'in gerçek formatını taşır.
- **Servis fiilleri tek yerde.** Tepsi ve arayüz aynı `commands/services_verbs.rs` yardımcılarını çağırır (başlatmada DNS önce, durdurmada DNS sonra) — tepside ikinci bir sıra yoktur.

### 3.2 İlk kurulum sihirbazı

1. **Kök klasör**: varsayılan `/Applications/StackPort`; disk alanı kontrolü (≥ 3 GB); klasör yerleşimi oluşturulur.
2. **Sistem hazırlığı** (her adım atlanabilir, sonradan Ayarlar'dan yapılabilir):
   - `.test` DNS: yazılacak dosya ve içeriği gösterilir → tek admin şifresi diyaloğu (`osascript … with administrator privileges`). Atlanırsa `.localhost` ile devam edilebileceği söylenir.
   - SSL CA: üretilir, login keychain'e güven (kullanıcı şifresi diyaloğu), Firefox varsa policy uygulanır ("Kuruluşunuz tarafından yönetiliyor" uyarısı açıklanır).
   - Terminal PATH entegrasyonu (`~/.zshrc` işaretli blok).
3. **Servis seçimi**: PHP 8.4 (+ isteğe bağlı diğer sürümler), Nginx, MySQL 8.4, phpMyAdmin, Composer, Node.js LTS. Kurulum kuyruğu ilerlemeyi gösterir (indir → doğrula → aç → yapılandır → derle). Nginx derlemesi için "~5 dk" uyarısı.
4. **Açılış ayarları**: oturumda başlat, hangi servisler otomatik başlasın.
5. **Bitti**: özet + "İlk siteni ekle".

Sihirbaz durumu saklanır; yarıda kesilirse kaldığı yerden devam eder; Ayarlar → "Sistem kurulumunu yeniden çalıştır" ile tekrar açılabilir. Plan 06: beş adım `root → system → packages → startup → done`; `setup.path` ya da `setup.autostart` hâlâ `pending` ise sihirbaz "Açılış ayarları" adımından devam eder; "İlk siteni ekle" Siteler sayfasını ekleme formu açık olarak getirir (`/sites?add=1`).

**Uygulandığı hâli (Plan 06):** `settings_rerun_setup` yalnızca `setup.completed` bayrağını indirir, tamamlanmış adımların durumunu değiştirmez — bu yüzden sihirbaz **"Servis seçimi" (`packages`) adımında açılır**, `dns`/`ssl` hâlâ `pending` ise `system`, `path`/`autostart` hâlâ `pending` ise `startup` adımında. `setup.packages` kasıtla okunmaz (backend onu hiç `done` yapmaz, okunsaydı hiçbir devam ediş "Açılış ayarları"na ulaşamazdı). İlk adım dışındaki her adımda **"Geri"** vardır, böylece yeniden çalıştırmanın atladığı adımlar erişilebilir kalır; "Sistem hazırlığı" adımından Geri kök adımına düşer; yapılandırılmış bir uygulamada bu adımın düğmesi "Devam et" olur ve `setup_create_root` kapıda idempotenttir: aynı kök için hiçbir şey değişmez (canlı `Supervisor`/`DnsService` korunur, boot geçişi yok), farklı bir kök "Kök klasör kurulumdan sonra değiştirilemez" ile reddedilir — kökü değiştirmenin tek kapısı kaldırma sihirbazıdır (kalıntı turu 13f4d62). Kaldırma çalışırken "Sistem kurulumunu yeniden çalıştır" reddedilir (`guard_uninstall_can_start`): sihirbaz açılışı yapılandırmayı yazar, silinmekte olan bir kökte bunun olmaması gerekir.

### 3.3 Ekranlar

- **Panel (Dashboard)**: üstte **istek rotası**: seçili sitenin adresinin bu Mac'te izlediği yol (tarayıcı, DNS, Nginx, PHP-FPM, MySQL), her durak canlı durumuyla. Duran ya da hata veren durakta çizgi kopar ve başlık sonucu düz cümleyle söyler ("Nginx durdu, siteler açılmaz"); aynı yerde "Tümünü başlat" vardır. Statik sitede PHP ve MySQL durakları rotada yer almaz; birden çok site varsa rota site seçerek değişir. Altında siteler ve servisler (satır başına Başlat/Durdur), phpMyAdmin düğmesi, sistem bilgisi ve sistem doctor özeti.
- **Servisler**: katalog (kurulu/kurulu değil, sürümler), kur/kaldır, sürüm ekle (PHP), MySQL sürüm seçimi; her servisin ayar sekmeleri. Paket başlığındaki **katalog çubuğu** aktif manifestin kaynağını (gömülü / çevrimiçi, güncelleme zamanı) gösterir ve "Kataloğu yenile" düğmesiyle çevrimiçi kataloğu çeker (§4.5.1). Kurulum sihirbazının paket adımında aynı çubuk ve paket başına sürüm seçici (`<select>`) vardır. Çalışan bir servisin yeni sürümü kurulduğunda kart, süreç yeniden başlayana kadar **çalışan** sürümü gösterir ve "yeniden başlat" notunu ekler (`ServiceStatus.pendingVersion`). Kurulu bir paketin aynı hattında yeni sürüm çıktığında sayfanın başında "Güncelleme var" kartı, kenar çubuğunda sayı görünür; tek tıkla **Güncelle** yeni sürümü kurar ve servisi yeniden başlatır (§4.5.2). Yeni bir seri (PHP 8.6, Node.js 26) çıktığında "Yeni seri çıktı" kartı onu **Kur** ve **Geç** düğmeleriyle duyurur (§4.5.3); güncellemelerden kalan eski sürümler toplam boyutlarıyla görünür ve servis durdurmadan tek tıkla silinir (§4.5.4).
- **PHP**: sürüm sekmeleri; form (memory_limit, upload/post boyutu, max_execution_time, max_input_vars, display_errors, error_reporting, date.timezone, opcache aç/kapa, opcache.validate_timestamps) + ham `php.ini` editörü + `php-fpm.conf` havuz formu (pm, max_children…) + eklenti listesi (salt okunur, derlenmiş). Kaydet → doğrula → php-fpm reload.
- **Nginx**: durum, portlar, `nginx.conf` formu (worker_processes, client_max_body_size, phpMyAdmin client_max_body_size, gzip, keepalive) + ham editör (özel `http` bloğu dosyası), site vhost önizlemesi, `nginx -t` çıktısı, reload.
- **MySQL**: durum, sürüm, port, data dizini boyutu, bağlantı bilgileri (kopyala; `.env` snippet'i), root şifresi değiştir, şifre sıfırla, `my.cnf` formu + ham editör, veritabanı listesi (oluştur/sil), phpMyAdmin'i aç.
- **Siteler**: kart listesi; ekle/düzenle/sil; site detayı: domain, klasör, PHP sürümü, SSL, force-https, alias'lar; eylemler: tarayıcıda aç, Finder'da aç, Terminal'de aç, loglar, Laravel doctor, `.env` yardımcısı.
- **SSL**: CA durumu (var / keychain'de güvenilir / Firefox policy), CA'yı güven/yenile, site sertifikaları (bitiş tarihi, yenile).
- **DNS**: TLD listesi (ekle/kaldır → admin diyaloğu), çözümleyici testi (`dscacheutil`), tarayıcı Secure-DNS uyarısı.
- **Loglar**: kaynak seçici (nginx error/access, site logları, php-fpm, php error, mysql error, laravel.log, uygulama), canlı takip, arama, temizle, Finder'da göster.
- **Ayarlar**: kök klasör, portlar, TLD'ler, PATH entegrasyonu, oturumda başlat, otomatik başlayacak servisler, gizli başlat, pencere modu, tema, dil, varsayılan CLI PHP sürümü, manifest/sürüm bilgisi, Tehlikeli bölge: kaldırma. Plan 06 kararları: kök klasör salt okunurdur (Finder'da göster); TLD listesi **salt okunur gösterilir ve DNS sayfasına bağlanır** (ekleme/kaldırma ayrıcalıklıdır, şifre diyaloğu ve resolver durumları oradadır); port değişikliği kaydedilmeden önce **sonuç listesi** bir onay penceresinde gösterilir (nginx yeniden üretilir ve yüklenir; MySQL `my.cnf` portu eşitlenir ve yeniden başlatma gerekir; DNS portu değişirse DNS servisi yeniden başlar ve resolver dosyaları yönetici şifresiyle yeniden yazılır) — şifre diyaloğu iptal edilirse kayıtlı ayar tutarlı kalır ve sayfa neyin beklediğini söyler; canlı `my.cnf` çalışan sunucudan yeniyse kalıcı bir "MySQL'i yeniden başlat" işareti görünür; oturum öğesi debug derlemelerinde kapalıdır ve nedeni yazılır; kurulu paketler manifest sürümüyle listelenir.

  **Uygulandığı hâli (Plan 06):** `settings_update` **önce kaydeder, sonra uygular** ve `{ view, consequences, applied, pending }` döner (ruling P1). `consequences` uygulanmaya *çalışılan* listedir (kayıt sonrası gerçeklere göre planlanır); onay penceresindeki liste `settings_preview`'dan gelir ve yalnızca önizlemedir (Task 8 kararı Q4). Uygulanamayan her sonuç `pending` satırıdır ve nedenini yazar; yönetici şifresi isteyen adım en sonda çalışır, iptal edilirse kayıtlı ayar tutarlı kalır ve sayfa "Tamamlanmayan adımlar" kutusunu gösterir. `MysqlRestartNeeded` **her zaman** `pending`'dir, asla `applied` değildir — çünkü hiçbir şey uygulanmamıştır, yapılacak iş kullanıcıdadır ("MySQL'i Servisler sayfasından yeniden başlat"; Task 8 kararı Q5). TLD listesi yalnızca gösterilir: `settings_update` bir `tlds` yaması gelirse `"TLD listesi DNS sayfasından yönetilir"` ile reddeder (tek kapı — Task 8 kararı Q7), bu yüzden `CertificateReissue` sonucu ve `NginxRerender`'ın "uzantılar" yarısı Ayarlar üzerinden artık üretilemez; DNS sayfası da bir sonuç listesi göstermez (Plan 07 kararı bekliyor). `settings_set_login_item` başarılı olursa `AppConfig.login_item` plist'i **yansıtır** (plist doğrudur, config eklenti cevap vermeden önce çizilen görünüm içindir; Task 8 kararı Q2). "MySQL'i yeniden başlat" işareti Ayarlar'da **düğmesiz bilgi şerididir**; düğme MySQL sayfasındadır (bir eylemin iki evi olmasın). Tehlikeli bölgenin üç kartı bir kaldırma sürerken kilitlenir (`locked`).
- **Sistem Doctor**: bulgular + tek tıkla düzeltme (bkz. 4.11).

### 3.4 Site ekleme akışı

1. "Site ekle" → klasör seç (varsayılan `www/`).
2. Algılama: `artisan` + `public/index.php` → Laravel (kök `public/`); `index.php` → PHP; aksi → statik.
3. Öneri: klasör adından slug + `.test`; benzersizlik ve hostname doğrulaması; PHP sürümü (varsayılan), SSL (açık), force HTTPS (açık), alias'lar.
4. Kaydet (Plan 05'te kesinleşen sıra): form doğrulanır → site sertifikası üretilir (vhost'un `listen 443 ssl` satırı sertifika diskteyse yazıldığı için önce gelir) → **tüm** site kümesi geçici bir aday ağaca yazılıp `nginx -t` ile sınanır; reddedilirse hiçbir şey kaydedilmez ve o denemede üretilen sertifika geri alınır → `sites.json` yedeklenip atomik yazılır → `configure_all` vhost'ları yeniden üretir → nginx reload (kapalıysa başlat; ilgili php-fpm kapalıysa başlat) → Laravel siteyse izin geçişi bir kez çalışır → Laravel doctor çalışır, bulgular tek tıkla düzeltme önerileriyle gösterilir. Kayıt başarılı olup yeniden üretim başarısız olursa hata "Site kaydedildi ama yapılandırma uygulanamadı" ipucuyla döner ve `sites:changed` yine de yayınlanır. `nginxReloaded: true`, `nginx -t` geçti ve SIGHUP iletildi demektir; nginx yeni yapılandırmayı ~250 ms içinde eşzamansız devreye alır.
5. Site silme vhost'u, site sertifikasını, `sites.json` kaydını ve StackPort'un o siteye ait kendi kalıntılarını siler: boş (dokunulmamış) `<id>.custom/` klasörü, `backups/env/<id>/` (`.env` yedekleri kimlik bilgisi içerir) ve sitenin iki nginx log dosyası — aynı kimlikle sonradan eklenen başka bir proje bunları devralmasın diye (Plan 05 kararı). Proje klasörüne ve kullanıcının `<id>.custom/` içine koyduğu dosyalara dokunmaz.

### 3.5 Laravel doctor (site başına)

Kontroller ve önerilen düzeltmeler: `.env` yok → `.env.example`'dan kopyala; `APP_KEY` boş → `php artisan key:generate`; `vendor/` yok → `composer install` (iş olarak, log akışıyla); `storage/` ve `bootstrap/cache/` yazılamıyor → `chmod -R u+rwX` (sahip farklıysa uyarı + çalıştırılacak `sudo chown -R <uid>:<gid> <yol>` komutu gösterilir; StackPort bu komutu çalıştırmaz — tek ayrıcalıklı işlem `/etc/resolver` yazımıdır; Plan 05 kararı). Bu izin geçişi bir Laravel sitesi eklenirken de bir kez kendiliğinden çalışır ve Laravel'in standart yazılabilir klasörleri (`storage/app`, `storage/framework/{cache,sessions,views}`, `storage/logs`, `bootstrap/cache`) eksikse oluşturur; `APP_URL` ≠ site adresi → `.env` güncelle; `DB_*` StackPort MySQL ile uyumsuz → `.env` güncelle + veritabanı yoksa oluştur; `composer.json` `php` kısıtı seçili sürümle uyumsuz → uyarı; `storage/logs/laravel.log` son hatalar. `.env` değişiklikleri yalnızca kullanıcı tıklayınca yapılır: önce **önizleme** (`anahtar, eski → yeni`), sonra **uygula**. Plan 05 kararları: yedek proje klasörüne değil StackPort'un kendi `backups/env/<site-id>/.env.bak-<zaman>` klasörüne yazılır (0700 klasör, 0600 dosya, son 5) — proje içindeki bir yedek Laravel'in standart `.gitignore`'unda yoktur ve kimlik bilgilerini repoya taşıyabilirdi; site silinince bu klasör de silinir. Okuyucu/yazıcı Laravel'in kullandığı phpdotenv ayrıştırıcısını birebir izler (tırnaklar, `\$`, `export`, çok satırlı değerler); dokunulmayan her satır bayt bayt korunur (CRLF, girinti, son satır sonu) ve dosya izinleri değişmez. Laravel'in yükleyemeyeceği bir `.env` (kapanmamış tırnak, `KEY=iki kelime`, bilinmeyen kaçış) **asla düzeltilmez**: doctor `envInvalid` bulgusunu satır numaralarıyla gösterir, önizleme/uygulama `ConfigInvalid` döner. Uygulamada yazılacak değerleri backend hesaplar (arayüzden gelen değer yok sayılır); önizlemeden sonra dosya değiştiyse `Conflict` (".env bu arada değişti") döner. Arayüz `PASSWORD|SECRET|KEY|TOKEN` içeren anahtarların değerlerini varsayılan olarak maskeler. Ek doctor bulguları: `envUnreadable` (var ama okunamıyor), `envInvalid`, `certificate` (site sertifikası yok / 30 günden az / süresi dolmuş), `overall` ("Site hazır"). İzin denetimi sembolik bağları izlemez ve bağ üzerinden klasör oluşturmaz (Envoyer tarzı sembolik `storage/` ayrı bir uyarı olarak raporlanır); her kök için 50 000 öğelik bütçeyle yürür, bütçe dolarsa "storage çok büyük; tamamı denetlenmedi" uyarısı verir ve yarım bir tarama hiçbir zaman "tamam" sayılmaz; iş olarak çalışan düzeltmelerde (composer install, key:generate) aynı site için aynı anda tek iş çalışır: aynı düzeltme yeniden istenirse çalışan işin kimliği döner, başka bir düzeltme istenirse iş bitene kadar `Conflict` ile reddedilir.

## 4. Sistem mimarisi

### 4.1 Kök klasör yerleşimi

```
/Applications/StackPort/
├── www/                          # kullanıcı projeleri
├── services/                     # kurulu paketler (sürüm başına ayrı klasör)
│   ├── php/8.4.28/{bin/php, sbin/php-fpm}
│   ├── nginx/1.30.9/{bin/nginx, conf/ (fabrika), html/}
│   ├── mysql/8.4.13/{bin, lib, share}          # mysqld-debug ve lib/plugin/debug silinir
│   ├── phpmyadmin/5.2.3/
│   ├── composer/2.11.4/composer.phar
│   ├── node/24.24.0/{bin, lib, include, share}
│   └── cacert/<tarih>/cacert.pem
├── config/                       # canlı, düzenlenebilir config'ler
│   ├── stackport.json            # uygulama ayarları
│   ├── sites.json                # site kayıtları
│   ├── php/8.4/{php.ini, php-fpm.conf, conf.d/}
│   ├── nginx/{nginx.conf, mime.types, fastcgi_params, snippets/, custom/http.conf, sites/<id>.conf, sites/<id>.custom/}
│   ├── mysql/8.4/my.cnf
│   ├── phpmyadmin/config.inc.php
│   └── composer/                 # COMPOSER_HOME (bkz. 4.9)
├── data/mysql/8.4/               # datadir (sürüm başına)
├── ssl/{ca/stackport-ca.pem, ca/stackport-ca.key (0600), sites/<ad>/{cert.pem (yaprak + CA, nginx için), leaf.pem, key.pem (0600), issued.json}}   # <ad> = site domain'i ya da yerleşik `_default` (varsayılan sunucu + phpMyAdmin)
├── logs/{nginx/, nginx/sites/, php/8.4/, mysql/, jobs/}
├── run/                          # pid dosyaları ve soketler (php-8.4.sock, mysql.sock)
├── bin/                          # PATH shim'leri: php, php82…php85, composer, node, npm, npx, mysql, mysqldump, nginx-stackport
├── tmp/                          # nginx temp, php upload/session, derleme alanı
├── cache/downloads/              # doğrulanmış arşivler (yeniden kurulum için)
└── backups/config/               # config yedekleri (son 5)
```

Kök klasörün yolu `~/Library/Application Support/com.aysimapos.stackport/app.json` içinde tutulur (uygulama ilk açılışta buradan bulur). Uygulama logları `~/Library/Logs/com.aysimapos.stackport/`.

Kök klasör dışında kalanlar (kaldırma ekranı hepsini listeler ve temizler): `/etc/resolver/<tld>` (admin), login keychain'deki CA, Firefox policy `defaults`, `~/Library/LaunchAgents/com.aysimapos.stackport.plist` (oturumda başlat), `~/.zshrc` PATH bloğu, yukarıdaki `app.json` ve log klasörü.

### 4.2 Yetki modeli

- Uygulama ve tüm servisler kullanıcı olarak çalışır. Root süreç yok, helper yok, sudoers yok.
- Tek ayrıcalıklı işlem: `/etc/resolver/<tld>` oluşturma/silme + `dscacheutil -flushcache; killall -HUP mDNSResponder`. `privileged/` modülü tek giriş noktasıdır: `resources/scripts/resolver.sh` ve küçük bir AppleScript sarmalayıcı (`resources/scripts/run-admin.applescript`, `on run argv` + `quoted form of` + `do shell script … with prompt … with administrator privileges`) çağrı başına özel bir `tmp/privileged/<uuid>/` klasörüne yazılır ve `osascript <sarmalayıcı> <açıklama> <script> <argümanlar…>` biçiminde, argümanlar argv olarak verilerek çalıştırılır (Rust tarafında kabuk/AppleScript metni birleştirilmez; Plan 04 kararı); `osascript` her hatada 1 ile çıkar, neden stderr'dedir: iptal (`-128`) `AdminCancelled` hatası olur; TLD'ler regex ile doğrulanır; birden fazla TLD tek scriptte toplanır (tek şifre).
- Keychain güveni kullanıcı domain'inde (`security add-trusted-cert -r trustRoot -p ssl -k <login>`); kullanıcı şifresi diyaloğu macOS'undur.
- `.env`/proje dosyaları yalnızca açık kullanıcı eylemiyle değiştirilir.

### 4.3 Ağ ve portlar

| Servis | Dinleme | Not |
|---|---|---|
| nginx | `*:80`, `[::]:80`, `*:443 ssl`, `[::]:443 ssl` | `http` bloğunda `allow 127.0.0.0/8; allow ::1; deny all;` → LAN 403 alır. `default_server` bilinmeyen host için StackPort bilgi sayfası döner. |
| php-fpm | `run/php-<x.y>.sock` (0660) | Sürüm başına havuz. |
| mysqld | `127.0.0.1:3306`, `run/mysql.sock` | `mysqlx=OFF`, `skip-name-resolve`. |
| DNS | `127.0.0.1:35353` UDP+TCP | Yalnızca yapılandırılmış TLD'lere cevap: A 127.0.0.1, AAAA ::1; diğerlerine REFUSED. |

Portlar Ayarlar'dan değiştirilebilir; her başlatmadan önce port boş mu kontrol edilir (wildcard bind denemesi **ve** `127.0.0.1:<port>`'a TCP bağlantı denemesi — `SO_REUSEADDR` yüzünden yalnızca loopback'te dinleyen başka bir sunucuyu bind denemesi yakalamaz), doluysa `lsof -nP -iTCP:<port> -sTCP:LISTEN` ile sahip süreç adı/pid gösterilir ve öneri verilir (ör. "Homebrew nginx çalışıyor").

### 4.4 Süreç yönetimi (supervisor)

- `process/child.rs`: `tokio::process::Command` ile spawn; `process_group(0)`; `env_clear` + gerekli env (PATH, HOME, PHPRC, PHP_INI_SCAN_DIR…); stdout/stderr `logs/<servis>.out.log`'a dosya olarak yönlendirilir; `kill_on_drop(false)`.
- Başlatma komutları: nginx `bin/nginx -p <root>/ -c config/nginx/nginx.conf -g "daemon off;"`; php-fpm `sbin/php-fpm -F -y config/php/8.4/php-fpm.conf -c config/php/8.4/php.ini -p <root>/` (env `PHP_INI_SCAN_DIR=config/php/8.4/conf.d`); mysqld `bin/mysqld --defaults-file=config/mysql/8.4/my.cnf` (foreground); DNS uygulama içi tokio görevi — pid tabanlı supervisor'a bağlanmaz: `dns/service.rs::DnsService` görevi yönetir, `dns` kimlikli bir `ServiceStatus` üretir ve supervisor ile aynı `service:status` olayını yayar; servis komutları (`services_*`) bu kimliği DNS servisine yönlendirir (Plan 04 kararı).
- Durum makinesi: `Stopped → Starting → Running → Stopping → Stopped`; `Failed { exit_code, log_tail }`. Sağlık kontrolü ile `Running`'e geçilir: nginx için pid canlı + `127.0.0.1:80`'e TCP bağlantı; php-fpm için soket bağlantısı; mysqld için `127.0.0.1:3306` TCP + `mysqladmin ping` (60 sn'ye kadar, init sonrası ilk açılış uzun sürebilir); DNS için kendine sorgu.
- Beklenmeyen çıkış: `Failed` + bildirim + log kuyruğu; otomatik yeniden başlatma politikası (2 dk içinde en fazla 3) ayarlanabilir.
- Durdurma: nginx SIGQUIT (graceful, 10 sn) → SIGTERM → SIGKILL; php-fpm SIGQUIT (10 sn) → SIGTERM → SIGKILL; mysqld SIGTERM (60 sn) → SIGKILL (sonraki açılışta crash recovery uyarısı); tüm sinyaller process group'a.
- Reload: nginx `-t` sonra SIGHUP; php-fpm SIGUSR2; mysqld reload yok (restart).
- Yetim süreçler: açılışta `run/*.pid` okunur; pid canlıysa ve exe yolu o servisin kendi binary'siyse (`proc_pidpath` ile doğrulama) süreç **devralınır** (poll ile izlenir; durdurulabilir); değilse pid dosyası temizlenir. Aynı paketin aynı serisinden **başka bir yama sürümü** de o servisin kendisi sayılır: yeni sürüm kurulup yeniden başlatılmadan uygulama kapanırsa eski süreç hâlâ soketi / data dizinini tutuyordur. Ayrıca pid dosyası olmayan ama `services/` altındaki binary'lerden çalışan süreçler doctor'da listelenir.
- Bağımlılık sırası: başlatmada DNS → php-fpm'ler → nginx; mysql bağımsız. Durdurmada ters sıra.

### 4.5 Kurulum motoru (installer)

- `resources/manifest.json`: paket → sürümler → `{ version, url, sha256, size, kind: tarGz|zip|file|sourceBuild, layout }`. Gömülü manifest (PHP 8.5.13 / 8.4.28 varsayılan / 8.3.37 / 8.2.36, Nginx 1.30.9, MySQL 8.4.13, Composer 2.11.4, Node 24.24.0 LTS, CA paketi 2026-12-03, phpMyAdmin 5.2.3) uygulama derlenirken sabitlenir; kullanıcı uygulamayı yeniden derlemeden yeni sürümleri **çevrimiçi katalogdan** alabilir (§4.5.1). Doğrulanan arşivler `cache/downloads/` altında tutulur.
- **Sürüm seçimi:** kurulum sihirbazı ve Servisler sayfası her paketin birden çok sürümünü listeler; sihirbazda paket başına sürüm seçici vardır ve seçilen (varsayılan olmayan) sürüm kurulur. Manifest artık adlandırmadığı kurulu bir sürüm katalogdan düşmez; "kurulu" olarak, varsayılan işaretlenmeden eklenir. Sihirbaz yalnızca **hiçbir sürümü kurulu olmayan** paketleri ön seçer; eski sürümü kurulu olanda kurulu sürüm yazılır ve yükseltme kullanıcının seçimidir. Kurulum yarıda kalırsa liste yenilenir, tekrar denemede kurulmuş paketler atlanır. Kurulum sürerken katalog, katalog yenilenirken kurulum başlatılamaz.
- Adımlar (her paket kendi adım listesini verir): `Download { url, sha256 }` (reqwest, ilerleme, devam ettirme yok; yarım dosya silinir) → `Verify` (sha256; uyumsuzsa `ChecksumMismatch` hatası, gerçek hash gösterilir, kurulum durur) → `Extract` (tar.gz/zip; `..` reddedilir; symlink'ler korunur; tek dosyalı SPC arşivleri hedef yerleşime yerleştirilir; `xattr -d com.apple.quarantine/com.apple.provenance`) → `Configure` (şablonlardan config üret, data dizini oluştur, MySQL `--initialize-insecure`) → `Build` (yalnızca nginx: kaynak tarball'lar indirilir, `PATH=/usr/bin:/bin:/usr/sbin:/sbin`, `MACOSX_DEPLOYMENT_TARGET=14.0`, `./configure` + `make -j<ncpu>` + `make install`; log canlı akar; `otool -L` ile yalnızca libSystem bağımlılığı doğrulanır) → `Link` (shim'ler).
- "Dosyadan kur…" gelişmiş seçeneği: kullanıcı kendi arşivini seçer; sha256 bilinmiyorsa açık uyarıyla devam edilir (upstream'in dosyayı yerinde değiştirmesi durumuna karşı kaçış yolu).
- Paket kaldırma: çalışıyorsa durdur → sitelerde kullanılıyorsa engelle/uyar → klasörü sil; CA paketi, PHP kuruluyken yalnızca yerini alacak başka bir sürümü varsa kaldırılır (PHP önce ona yönlendirilir); CA paketi değişince çalışan php-fpm'ler yeniden yüklenir; MySQL için data dizini ayrıca "veriyi de sil" onayı ister.
- Nginx yapılandırma bayrakları: `--with-http_ssl_module --with-http_v2_module --with-http_realip_module --with-http_gzip_static_module --with-http_gunzip_module --with-http_stub_status_module --with-http_sub_module --with-threads --with-pcre=<pcre2> --with-pcre-jit --with-zlib=<zlib> --with-openssl=<openssl> --with-openssl-opt='no-apps no-docs no-tests no-legacy no-module'` ve StackPort yollarına göre `--prefix/--conf-path/--pid-path/--error-log-path/--http-log-path/--http-*-temp-path`.
- Uzun işler **job** olarak modellenir: `{ id, kind, title, status, progress, log[] , cancelable }`; UI tek bir iş kuyruğu paneli gösterir; indirme/derleme iptal edilebilir.

#### 4.5.1 Çevrimiçi katalog

- Aktif manifest kaynağıyla birlikte `AppState` içinde `RwLock<ActiveCatalog>` olarak tutulur: açılışta gömülü manifest, kök benimsendiğinde geçerli **ve daha yeni** bir önbellek varsa o (yoksa gömülü), "Kataloğu yenile" sonrası doğrulanmış uzak manifest. Rehberli kaldırma kökü silince gömülü manifeste dönülür.
- **Hangi katalog geçerli:** manifestin `revision` alanı (`YYYYMMDDNN`) her yayımda **artırılır**. Önbellek gömülüden, uzak manifest aktif olandan büyük `revision` taşımıyorsa kullanılmaz; böylece eski bir önbellek yeni derlemenin sürümlerini gizleyemez, geride kalmış bir uzak dosya da sürüm düşüremez. `revision` yoksa 0 sayılır.
- Kaynak: varsayılan `https://raw.githubusercontent.com/AysimaPos/stackport-guncelleme/main/manifest.json`; `STACKPORT_MANIFEST_URL` ortam değişkeniyle (yalnızca HTTPS, ya da test için loopback HTTP) değiştirilebilir. Liste uygulamadan ayrı güncellendiği ve kimlik bilgisi göndermeden okunduğu için ayrı ve herkese açık `AysimaPos/stackport-guncelleme` deposunda yayımlanır; adrese ulaşılamazsa gömülü/önbellek manifest kullanılmaya devam eder.
- **Yayımlama:** listenin güncel hâli açık depodaki `manifest.json`'dur ve onu günlük robot besler (aşağıda). Elle değişiklik (varsayılanın değişmesi, ömrü biten bir serinin çıkarılması) ve yeni bir derleme öncesinde önce açık depodaki dosya `src-tauri/resources/manifest.json` üzerine alınır, düzenlenir, `revision` artırılır, testler geçince aynı dosya değiştirilmeden açık depoya kopyalanır. `the_published_catalog_is_adopted_from_its_default_address` testi (`STACKPORT_IT=1`, `--ignored`) yayımlanan dosyayı gerçek adresinden doğrular; `STACKPORT_MANIFEST_URL` ile yayımlanmamış bir dosyaya da yöneltilebilir.
- **Robot** (`stackport-guncelleme` deposu, `.github/workflows/update.yml`, günde bir, macOS arm64): her paketin resmi kaynağına bakar, yeni sürümü indirir, yayıncının sağlama toplamıyla karşılaştırır (OpenSSL, PCRE2 ve zlib için GitHub'ın verdiği toplam; yalnızca imza yayımlayan nginx için HTTPS), programı çalıştırıp dener (nginx derlenir, MySQL boş bir veri diziniyle ilklenir) ve ancak ondan sonra listeye yazar. Programları indirip çalıştıran iş depoyu yalnızca okuyabilir; yazma yetkisi olan ayrı iş hiçbir program çalıştırmaz ve aldığı listeye güvenmez: yalnızca aynı serideki yeni sürümlere, paket başına en fazla bir yeni seriye ve yayıncının kendi adreslerine izin verir, her yeni dosyayı kendisi indirip toplamını doğrular, açılış bilgisinin (`kind`, `stripComponents`) değişmediğine ve yeni seriyi yayıncının gerçekten desteklediğine bakar, `revision` değerini kendisi verir. Listedeki bir sürümün yerine yalnızca **aynı serinin** yenisi geçer (seriler uygulamadaki `Package::line` ile aynıdır: PHP ve MySQL `major.minor`, ötekiler ana sürüm, CA paketi tek seri); nginx'te yalnızca kararlı dallar (çift ikinci sayı) sayılır. PHP, Node.js (yalnızca LTS almış), Composer ve phpMyAdmin'de çıkan **yeni seri** aynı denemelerden geçip listenin başına ek olarak konur, `default` olmaz. MySQL 8.4 LTS'te kalır, çünkü uygulama veritabanlarını seriler arasında taşımaz. Henüz eklenemeyen bir yeni seri işi yalnızca pazartesi günleri başarısız yapar. Nginx'in derlendiği OpenSSL (3.5), PCRE2 (10) ve zlib (1.3) yalnızca yeni bir nginx sürümüyle birlikte ilerler; bir nginx sürümü hep aynı tarifle derlenir. Bir kaynağın bozulması ötekileri durdurmaz: bulunanlar yayımlanır, iş yine de başarısız biter ki GitHub e-posta göndersin. Hızlı olması önemlidir: MySQL, yeni yama çıkınca eskisinin dosyasını sunucudan kaldırır. Robot listedeki dosyaların hâlâ yerinde ve aynı toplamda olduğunu da her gün denetler; değilse iş başarısız biter. Robotun testleri yayımlanan listeyle değil, sabit bir kopyayla (`robot/test_manifest.json`) çalışır: robot listeyi kendisi değiştirdiği için canlı listedeki bir sürümü adıyla bekleyen test ertesi gün düşer ve robotu durdurur. İki iş de dalın güncel ucunu alır (`ref`), böylece sırada beklemiş bir çalışma eski listeyle yayın yapmaya kalkmaz.
- **Otomatik yenileme** (`app/updates.rs`): kurulum tamamlandıysa uygulama açılışta ve sonra 6 saatte bir listeyi sessizce yeniler (süre sayaçla değil saatle ölçülür, çünkü sayaçlar Mac uyurken durur); hata yalnızca loglanır ve 15 dakika sonra yeniden denenir. Kurulum bitmeden arka plan yenilemesi yapılmaz — sihirbaz listeyi "Paketler" adımı açılırken kendisi yeniler, böylece kurulum sürerken liste değişmez.
- Uzak manifest **güvenilmeyen girdi** sayılır (`installer/catalog.rs`, `Manifest::validate`): yalnızca HTTPS — yönlendirmeler dahil her adımda — (kullanıcı bilgisi, sorgu ve çapa yok), en fazla 1 MiB gövde (akış sırasında kesilir), şema sürümü 1, paket başına boş olmayan sürüm listesi, tekrar eden sürüm yok, paket başına en fazla bir `default`, sürüm/seri/varlık anahtarı/derleme anahtarı/dosya adı/derleme klasörü için güvenli belirteç alfabesi (ayraç, `..`, baştaki nokta yok), her URL HTTPS ve son segmenti güvenli dosya adı, her sha256 64 onaltılık, `stripComponents` ≤ 8, serinin sürümün kendisi ya da noktalı öneki olması, kayıtlı her paketin (cacert, php, nginx, mysql, phpmyadmin, composer, node) manifestte bulunması ve her sürümünün o paketin kurulum adımlarının aradığı dosyaları (`Package::manifest_needs`) taşıması; PHP ve MySQL'de seri zorunludur ve `major.minor`'a eşittir.
- Başarıda: gövde `<root>/cache/manifest.json` dosyasına atomik yazılır, aktif manifest değiştirilir, `packages:changed` ve `settings:changed` olayları yayılır. Önbellek yazımı `sites_ops` kilidi altında ve kök hâlâ aynıysa yapılır: kaldırma sırasında gelen bir yanıt silinen klasörü geri oluşturmaz. Herhangi bir hata (ağ, HTTP 5xx/404, bozuk JSON, doğrulama hatası, 1 MiB aşımı) aktif manifesti ve önbelleği **değiştirmeden** Türkçe `AppError` döner.
- Açılışta/kök değişiminde `cache/manifest.json` okunur: eksik, boş, 1 MiB üstü, çözülemeyen, doğrulamadan geçmeyen ya da gömülüden yeni olmayan önbellek sessizce yok sayılır ve gömülü manifest kalır.
- Komutlar: `packages_catalog_info` (kaynak, `fetchedAt`, URL) ve `packages_refresh_catalog` (aynı alanlar + `updated`). UI'daki ortak `CatalogBar` bileşeni ikisini kullanır; yeni katalogda ve "zaten güncel" durumunda ayrı toast, hatada mevcut durum görünür kalarak hata toast'ı gösterilir.

#### 4.5.2 Güncellemeler

- `CatalogEntry.updates` (`services/updates.rs`): kurulu her **sürüm hattı** için, hattın en yeni kurulu sürümünden daha yeni bir liste sürümü varsa `{ from, to, series }`. Hat `Package::line` ile belirlenir: PHP ve MySQL'de `major.minor`, CA paketinde tek hat, ötekilerde ana sürüm. PHP 8.4 kuruluyken 8.5 güncelleme sayılmaz.
- `packages_update { id, version }` tek bir iştir: sürümü eskisinin **yanına** kurar (eski süreç çalışmaya devam eder), ayarlar yeniden üretilir, sonra yalnızca **hâlâ eski sürümü çalıştıran** servis yeniden başlatılır (`Supervisor::restart_outdated`, karar `ops` kilidi altında). Durmuş servis durmuş kalır, kapatılmış "açılışta başlat" kapalı kalır (`AppConfig::autostart_by_default` yalnızca ilk kurulumda açar).
- Eski süreç durdurulmadan önce yeni sürüm mevcut ayarları kendi denetleyicisiyle sınar (`Runtime::pre_reload`: `nginx -t`, `php-fpm -t`, `mysqld --validate-config`). Reddederse eski süreç çalışmaya devam eder ve iş nedenini söyleyerek başarısız biter.
- Bir paketin sürümü kurulurken ya da güncellenirken o paketin hiçbir sürümü kaldırılamaz (aynı `InFlight` kaydı).
- Yeni sürüm yine de başlamazsa iş başarısız biter ve geri dönüş yolunu söyler (yeni sürümü kaldırıp servisi başlatmak). Bu durumda hiçbir sürüm silinmez.
- UI: Servisler sayfasının başında "Güncelleme var" kartı (her satırda `8.4.28 → 8.4.29` ve **Güncelle**), o sürümün satırında rozet ve "Kur" yerine **Güncelle**, kenar çubuğunda sayı (güncellemeler + yeni seriler). Paketler alt alta tam genişlikte kartlardır: solda paketin renginde başlık bölmesi, sağda her kartta aynı hizada duran sürüm, durum, etiket ve işlem sütunları; önce servisler, sonra web uygulaması ve araçlar, her kartta sürümler yeniden eskiye (`packageOrder.ts`). Kaldırma sorusu kendi satırının altında açılır. Aynı paketin ikinci kurulumu ilki bitene kadar kapalıdır. Uygulama hiçbir güncellemeyi kendiliğinden kurmaz.

#### 4.5.3 Yeni seriler

- `CatalogEntry.newSeries` (`services/series.rs`): paket kuruluysa, kurulu her sürümden yeni olan ve kullanıcının **görmediği** seriler `{ series, version }`. Görülenler `AppConfig.seenSeries` içindedir (`installer/news.rs`): sihirbaz bitince listedeki her seri, kurulan her seri ve **Geç** denen seri görülmüş sayılır. Alan yokken (bu özellikten önce kurulmuş uygulama) ilk arka plan denetimi, uygulamanın derlendiği listeyi başlangıç kabul eder; o ana kadar hiçbir şey duyurulmaz.
- Kart her pakette sonucu söyler: PHP yan yana kurulur ve siteler serisinde kalır; Node.js'te `node`/`npm` komutları yeni seriye geçer, geri dönmek için yenisi kaldırılır.
- Arka planda yeni liste alındığında, önceki listede olmayan bir seri varsa ve pencere görünmüyorsa **bir** macOS bildirimi gösterilir (`app::notify::announce_series`). Aynı seri ikinci kez bildirilmez.
- Uygulama yeni seriyi kendiliğinden kurmaz, `defaultPhp` değişmez.

#### 4.5.4 Eski sürümler

- Tek kural (`services::updates::replaced_by`): PHP ve MySQL'de seriler yan yana kullanılır (`Package::side_by_side`), bu yüzden bir sürümün yerini yalnızca aynı serinin yenisi alır; öteki paketlerde yalnızca en yeni kurulu sürüm kullanılır. Yeri alınmış bir sürüm listede "Eski sürüm" rozeti taşır, ona güncelleme önerilmez; kurulu değilse kurulması `Conflict` ile reddedilir ve UI "… kuruluyken kullanılmaz" der.
- Kaldırma, yalnızca bir süreç **tam o sürümü** çalıştırıyorsa reddedilir (`Supervisor::uninstall_guard`); sürümünü söyleyemeyen canlı süreç o sürümü çalıştırıyor sayılır. Yenisi kuruluyken hâlâ eskisi çalışıyorsa mesaj durdurmayı değil yeniden başlatmayı önerir.
- Başarılı bir güncelleme, o ana kadar **çalışan** sürümü geri dönüş yolu olarak bırakır ve aynı serinin öteki eskilerini siler; arada kurulup reddedilmiş bir sürüm geri dönüş yolu sayılmaz. Servis durmuşsa yeni sürüm henüz denenmemiştir, hiçbir sürüm silinmez. Servisi olmayan araçlarda (Node.js, Composer…) geri dönüş yolu bir önceki kurulu sürümdür. Başka seriler ve kullanıcının kendi dosyalarını taşıyan sürümler (`Package::holds_user_files`; Node.js'e `npm install -g` ile kurulan paketler) kendiliğinden silinmez.
- `packages_remove_replaced` yeri alınmış bütün sürümleri siler; silinemeyen biri ötekileri durdurmaz, ilk hata sonda bildirilir. UI önce sürümleri ve boyutlarını (`CatalogVersion.bytes`) gösterip onay ister.
- Kurulu başka bir sürümün de kullandığı ayar ve veriler (`CatalogVersion.sharesData`) istense bile silinmez.

### 4.6 Servis kataloğu ve arayüzler

```rust
pub enum PackageKind { Runtime, Tool, WebApp }
pub trait Package {
    fn id(&self) -> &'static str;                       // "php", "nginx", "mysql", "phpmyadmin", "composer", "node", "cacert"
    fn kind(&self) -> PackageKind;
    fn versions(&self, manifest: &Manifest) -> Vec<VersionInfo>;
    fn installed(&self, paths: &Paths) -> Vec<InstalledVersion>;
    fn install_steps(&self, version: &VersionInfo, paths: &Paths) -> Vec<InstallStep>;
    fn post_install(&self, version: &InstalledVersion, ctx: &Ctx) -> Result<(), AppError>;   // config üret, init, shim
    fn uninstall(&self, version: &InstalledVersion, ctx: &Ctx) -> Result<(), AppError>;
}
pub trait Runtime {
    fn instance_id(&self) -> String;                    // "nginx", "php-8.4", "mysql-8.4", "dns"
    fn command(&self, ctx: &Ctx) -> Result<SpawnSpec, AppError>;   // binary, args, env, cwd, log
    fn health(&self, ctx: &Ctx) -> HealthCheck;
    fn stop_signal(&self) -> StopPolicy;                // sinyal sırası ve süreler
    fn reload(&self, ctx: &Ctx) -> Result<(), AppError>;
    fn config_files(&self, ctx: &Ctx) -> Vec<ConfigFile>;
    fn log_files(&self, ctx: &Ctx) -> Vec<LogFile>;
    fn dependencies(&self) -> Vec<String>;
}
```

`services/registry.rs` tüm paketleri ve çalışan örnekleri tutar; yeni bir servis (Mailpit, Redis) yalnızca yeni bir modül + manifest girdisi + şablon demektir.

### 4.7 Config üretimi ve düzenleme

- Şablonlar `resources/templates/*.j2` (minijinja): `nginx.conf`, `site.conf`, `default-server.conf`, `phpmyadmin.conf`, `php.ini`, `php-fpm.conf`, `my.cnf`, `config.inc.php`, shim scriptleri.
- İki katman: **üretilen** dosyalar (nginx.conf, sites/<id>.conf) form değişince yeniden yazılır; **kullanıcı** dosyaları (`custom/http.conf`, `sites/<id>.custom/*.conf`, `php/<v>/conf.d/99-custom.ini`, `my.cnf`, `php.ini`) hiçbir zaman sessizce ezilmez — tek istisna StackPort'un yönettiği yol anahtarlarıdır (`my.cnf` içindeki `basedir`, `datadir`, `socket`, `pid-file`, `log-error`): bunlar kurulum/sürüm yükseltmede yerinde yeniden yazılır, ayar anahtarlarına dokunulmaz (Plan 03 kararı). Aynı kural `php.ini` içindeki iki MySQL soket anahtarı için geçerlidir (`mysqli.default_socket`, `pdo_mysql.default_socket` → `run/mysql.sock`): `configure_all` bunları mevcut `php.ini`'de yerinde düzeltir ya da sona ekler, dosyanın başka hiçbir baytına dokunmaz (Plan 05 kararı — aksi halde ayar yalnızca yeni kurulan PHP'lere ulaşırdı). Ham editör üretilen bir dosyayı açarsa "form kaydedilince yeniden üretilir" uyarısı gösterir (salt okunur önizleme). `custom/http.conf` içinde formun yönettiği yönergeler (`worker_processes`, `client_max_body_size`, `gzip`, `keepalive_timeout`) tekrar yazılamaz — nginx bunları "duplicate" diye reddeder; arayüz bu hatayı forma yönlendiren bir ipucuyla gösterir.
- Kaydetme hattı: adayı `tmp/<servis>/validate/<uuid>/` altına yaz → doğrula (`nginx -t -p <root>/ -c <aday nginx.conf>`, `mysqld --defaults-file=<tmp> --validate-config`, `php -n -c <aday> -r 'exit(0);'` — PHP bozuk ini'de exit 0 verdiği için çıktı da taranır: `syntax error`, `Warning:`, `Fatal error`; `php-fpm -t -y <aday> -c <php.ini> -p <root>` — `ERROR:` satırları) → yedek (`backups/config/<servis>/<seri>/<ad>.bak-<zaman>`, son 5) → atomik `rename` → reload → sonuç toast'u. Yedek doğrulamadan **sonra** alınır (Plan 02b kararı: reddedilen bir düzenleme yedek rotasyonunu kirletmesin). Doğrulama hatası ham çıktıyla gösterilir, eski dosya korunur; reload hatası kaydı geri almaz, ayrıca bildirilir. Bu hattın **iki adlandırılmış istisnası** vardır (Plan 03 ve Plan 06): StackPort'un yönettiği yol anahtarlarını eşitleyen `mysql::cnf::sync_managed_paths` ve Ayarlar'dan gelen port değişikliğini canlı `my.cnf`'e yazan `mysql::cnf::sync_port` yedeksiz ve `--validate-config`'siz yazar (değer `u16`, sözdizimsel olarak geçersiz olamaz; ikisi de açılışta/kurulumda çalışır) — elle düzenlenmiş bir `my.cnf` bu iki yolda `*.bak-<zaman>` bırakmaz. Bunun yedekli hâle getirilmesi Plan 07 listesindedir.
- php.ini varsayılanları: `memory_limit=512M`, `upload_max_filesize=256M`, `post_max_size=256M`, `max_execution_time=300`, `max_input_vars=5000`, `display_errors=On`, `error_reporting=E_ALL`, `date.timezone` (sistemden `/etc/localtime`), `opcache.enable=1`, `opcache.enable_cli=0`, `opcache.validate_timestamps=1`, `opcache.jit=off`, `openssl.cafile`/`curl.cainfo` → cacert.pem, `session.save_path`, `sys_temp_dir`, `error_log` → `logs/php/<v>/php-error.log`, `mysqli.default_socket` / `pdo_mysql.default_socket` → `run/mysql.sock` (`DB_HOST=localhost` da `127.0.0.1` gibi çalışsın diye; Plan 05 kararı). `zend_extension` satırı yazılmaz (opcache derlenmiş).
- php-fpm.conf: `pid`, `error_log`, havuz `www`: `listen=run/php-<v>.sock`, `listen.mode=0660`, `pm=dynamic`, `pm.max_children=10`, `pm.start_servers=2`, `pm.min_spare_servers=1`, `pm.max_spare_servers=3`, `pm.max_requests=500`, `request_terminate_timeout=300`, `catch_workers_output=yes`, `clear_env=no`.
- my.cnf: `basedir`, `datadir`, `socket`, `pid-file`, `log-error`, `port`, `bind-address=127.0.0.1`, `mysqlx=OFF`, `skip-name-resolve`, `character-set-server=utf8mb4`, `collation-server=utf8mb4_0900_ai_ci`, `lower_case_table_names=2`, `innodb_buffer_pool_size=256M`, `innodb_redo_log_capacity=64M`, `innodb_flush_log_at_trx_commit=2`, `performance_schema=OFF`, `max_connections=50`; `[client]` `user=root`/soket/port.
- Laravel site şablonu (özet): `server_name {{domain}} *.{{domain}} {{aliases}}`, `root {{public}}`, `index index.php`, `client_max_body_size {{max}}`, `location / { try_files $uri $uri/ /index.php?$query_string; }`, favicon/robots sessiz, `error_page 404 /index.php`, `location ~ \.php$ { fastcgi_pass unix:{{sock}}; fastcgi_param SCRIPT_FILENAME $realpath_root$fastcgi_script_name; fastcgi_param DOCUMENT_ROOT $realpath_root; include fastcgi_params; fastcgi_hide_header X-Powered-By; fastcgi_read_timeout 300; }`, `location ~ /\.(?!well-known).* { deny all; }`, `include sites/{{id}}.custom/*.conf;`; SSL açıksa 443 bloğu + `http2 on`; force HTTPS açıksa 80 bloğu `return 301 https://$host$request_uri;`. Site logları `logs/nginx/sites/<id>.{access,error}.log`. Tür ayrımı (Plan 05 kararı): `static` site `index index.html index.htm;` + `try_files $uri $uri/ =404;` üretir ve PHP location'ı içermez; düz `php` sitesi de Laravel gibi `try_files $uri $uri/ /index.php?$query_string;` alır (WordPress gibi ön denetleyicili uygulamalar ek ayarsız çalışsın; gerçek dosyalar yine önce gelir — kullanıcı `location /`'ı özel include'dan geçersiz kılamaz, çünkü ikinci bir `location /` "duplicate" olur) ama `error_page 404 /index.php` yalnızca Laravel'dedir. PHP location'ı `try_files $uri =404;` ile başlar ve ardından `snippets/php-<seri>.conf` dahil edilir (var olmayan betik FPM'e gitmez). `root` çift tırnaklı tek bir nginx sözcüğü olarak yazılır: boşluk, kesme işareti, `;`, `{`, `}` ve Türkçe harfler serbesttir; `"`, `\`, `$` ve kontrol karakterleri nginx'te ifade edilemediği için hem formda hem üretimde reddedilir. Force-HTTPS aynı adlar için **ayrı** bir 80 portu `server` bloğudur ve yalnızca sitenin sertifikası kullanılabilir durumdaysa üretilir (aksi halde site HTTP'de açılır). PHP serisi kaldırılmış bir site varsayılan seriye düşer; hiç PHP yoksa PHP location'ı 503 döner. Her sitenin sertifikası kendi `server` bloğunda tanımlanır; `_default` çifti yalnızca yedek sunucuda kalır.
- phpMyAdmin: `phpmyadmin.test` sitesi, varsayılan PHP sürümünün havuzu, `fastcgi_param PHP_VALUE "error_reporting=E_ALL & ~E_DEPRECATED\ndisplay_errors=0"` (5.2.3 resmen PHP < 8.4 ister, 8.4/8.5'te deprecation uyarısı verir), `config.inc.php`: `host=127.0.0.1`, root şifresi boşken `auth_type=config`, `user=root`, `password=''`, `AllowNoPassword=true` (otomatik giriş); şifre belirlenmişse `auth_type=cookie`, `AllowNoPassword=false` ve dosyada kullanıcı/şifre satırı yok (phpMyAdmin giriş formu sorar); `blowfish_secret` 32 bayt rastgele, `TempDir` → `tmp/phpmyadmin`, `setup/` dizini `deny`. Şifre değişince (ve her açılışta) dosya yeniden üretilir. phpMyAdmin vhost'unun gövde sınırı sabit değildir: `nginx.phpMyAdminClientMaxBodySize` (`stackport.json`, varsayılan `256m`, Nginx sayfasındaki formdan düzenlenir) `client_max_body_size` satırına yazılır — sunucu düzeyindeki bu değer `http` bloğundakini ezdiği için büyük SQL yedeği yüklemesi yalnızca bu ayarla açılır; PHP tarafındaki `upload_max_filesize`/`post_max_size` ayrıca geçerlidir. Geçersiz veya nginx'in `NGX_MAX_OFF_T_VALUE` sınırını aşan boyut değerleri açılışta varsayılana onarılır (nginx `-t` her başlatmada geçmeli).

### 4.8 DNS ve SSL

- DNS sunucusu (`dns/server.rs`, simple-dns + tokio): yalnızca `config.tlds` altındaki isimlere cevap; A → 127.0.0.1, AAAA → ::1, diğer tipler NOERROR/boş; TTL 60; başka isimlere REFUSED. Uygulama içinde çalışır; "servis" olarak gösterilir (autostart varsayılan açık).
- Resolver dosyası içeriği: `nameserver 127.0.0.1\nport 35353\n`. TLD ekleme/kaldırma `privileged/` üzerinden.
- Tarayıcı Secure DNS (DoH) açıksa `.test` çözülmeyebilir; DNS ekranı bunu test eder ve tarayıcı bazında çözüm anlatır. `.localhost` her zaman çalışır (sıfır kurulum) ve TLD listesine eklenebilir.
- CA: `ssl/ca/` (rcgen, ECDSA P-256, CN "StackPort Local CA", 10 yıl). Güven: `security add-trusted-cert -r trustRoot -p ssl -k ~/Library/Keychains/login.keychain-db`. Firefox: `defaults write ~/Library/Preferences/org.mozilla.firefox EnterprisePoliciesEnabled -bool TRUE` + `Certificates` sözlüğünde `Install=[<ca.pem yolu>]`; kaldırmada geri alınır. Güven durumu tarayıcıların yaptığı değerlendirmenin aynısıyla okunur: `security verify-cert -c <yerleşik yaprak> -c <CA> -p ssl -n localhost` (çapa verilmez; 0 çıkış = güvenilir). Keychain'deki CA kopyaları `security find-certificate -c "StackPort Local CA" -a -Z` ile bulunur; güveni kaldırma `security delete-certificate -Z <sha256> -t` ile (sertifika + kullanıcı güven ayarı). Firefox policy'si `defaults write org.mozilla.firefox Certificates -dict-add Install '( "<yol>" )'` ile yazılır (kardeş anahtarlar korunur), `defaults export … | plutil -extract Certificates json` ile okunur; `EnterprisePoliciesEnabled`'ı StackPort açtıysa kaldırırken kapatır (`ssl.firefoxEnterpriseEnabledByUs`). Firefox policy'leri açılışta okur → "Firefox'u yeniden başlat" uyarısı.
- Yerleşik `_default` sertifikası (varsayılan sunucu + phpMyAdmin): SAN `localhost`, `phpmyadmin.localhost`, her TLD için `phpmyadmin.<tld>`, `127.0.0.1`, `::1`; nginx kuruluysa `configure_all` CA'yı ve bu sertifikayı hazır eder ve `listen 443 ssl` üretir (hazırlanamazsa nginx yalnızca HTTP ile çalışır). Site sertifikası: SAN `domain`, `*.domain`, alias'lar, `127.0.0.1`; EKU serverAuth; 398 gün (macOS TLS politikasının üst sınırı; daha uzunu `CSSMERR_TP_CERT_SUSPENDED` verir); SAN listesi ya da CA değişince yeniden üretilir; açılışta 30 günden az kalanlar yenilenir ve nginx reload edilir. CA yenilenirse tüm site sertifikaları yeniden üretilir ve güven adımı tekrarlanır.

### 4.9 Araçlar ve PATH

- `bin/` shim'leri sh scriptleridir (`resources/templates/shims/*.sh.j2`): `php` (varsayılan sürüm; cwd'den yukarı `.php-version` dosyası aranır), `php82`…`php85`, `composer` (`exec "$PHP" "$PHAR" "$@"`), `node`/`npm`/`npx`/`corepack` (kurulu Node), `mysql`/`mysqldump`/`mysqladmin` (aktif MySQL, `--defaults-file` ile soket), `nginx-stackport` (`-p`/`-c` sabitlenmiş). Hepsi `PHPRC`/`PHP_INI_SCAN_DIR` ayarlar.
- `COMPOSER_HOME`: `~/.composer` veya `~/.config/composer` zaten varsa o kullanılır; yoksa `config/composer/`.
- `~/.zshrc` bloğu: `# >>> StackPort >>>` … `export PATH="/Applications/StackPort/bin:$PATH"` … `# <<< StackPort <<<`; toggle ile eklenir/kaldırılır; başka kabuk dosyaları (`.bash_profile`) isteğe bağlı.

**Uygulandığı hâli (Plan 06):**

- **Node 24 LTS** (gömülü manifestte 24.24.0) birinci sınıf bir pakettir (`services/node.rs`, manifest `node`); Node 26 arşivinde `corepack` modülü olmadığı için manifest'e eklenmez — `bin/corepack` shim'i kırılır. `bin/node` doğrudan binary'ye gider; `bin/npm`, `bin/npx`, `bin/corepack` ise arşivdeki `#!/usr/bin/env node` sembolik bağlarını **kullanmaz**, CLI betiğini doğrudan çağırır (`exec "<node>" "<cli>.js" "$@"`) — aksi halde shim'ler yalnızca StackPort'un `bin/` klasörü zaten PATH'teyken çalışırdı. Node kaldırılırken shim'ler koşulsuz silinmez: Composer'daki kural yansıtılır, kurulu başka bir sürüm varsa shim'ler ona yönlendirilir.
- **Blok düzenleyici** (`shell/path.rs`) üç kurala uyar: (1) kök `export PATH="…"` satırına **kaçışlanarak** yazılır (`dquote_escape`) ve `validate_root` alnum + `._-/+@%:,=` dışındaki her şeyi (kontrol karakterleri dahil) reddeder — kullanıcı kökü giriş kabuğuna kod sızdıramaz; (2) yazım **iki geçişlidir**: önce her dosya için karar verilir, sonra yazılır, böylece ikinci dosyadaki bir ret ilk dosyayı yarım değiştirmiş bırakmaz (başarısız geçiş neyin yazıldığını adlandırır); (3) düzenleme **bayt koruyucudur** (`split_inclusive('\n')`): CRLF, girinti, son satır sonu ve kullanıcının kendi satırları aynen kalır; klasör olan ya da sembolik bağ hedefi kaybolmuş bir `~/.zshrc` reddedilir, hiçbir zaman düz dosyayla değiştirilmez.
- **Oturum öğesi** `~/Library/LaunchAgents/` altındaki plist'tir ve StackPort'a ait olup olmadığı **yapısal** olarak karara bağlanır (`plist` crate'i ile ayrıştırma): sözlük olacak VE `Label` paket kimliğine eşit olacak ya da `Program`/`ProgramArguments[0]` `…/Contents/MacOS/` işaretinden sonra yalnızca uygulamanın çalıştırılabilir adıyla bitecek (büyük/küçük harf duyarsız — birim büyük/küçük harf ayırmayan bir disk aynı dosyayı iki yazımla da verir). Metin içinde kimlik "geçen" hiçbir dosya silinmez. Autostart eklentisi debug derlemelerinde kayıtlı değildir; `settings_set_login_item` orada nedenini yazan bir hata döner.

### 4.10 Yerleşik güvenlik ve dayanıklılık kuralları

- Dışarıya kapalı: tüm dinlemeler loopback'e sınırlı (nginx `deny all` ile). macOS uygulama güvenlik duvarı açılırsa nginx için "gelen bağlantı" sorusu çıkabilir; doctor bunu açıklar.
- İndirmeler sha256 ile; arşiv açma `..`/mutlak yol reddi; symlink hedefleri kök dışına çıkamaz.
- Kullanıcı girdileri: domain/TLD `^[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)*$`, yollar canonicalize edilip kök/`www` altında olduğu doğrulanır (site klasörü kök dışında da olabilir; sadece `services/config/data` yazımları kök içine kilitlidir).
- MySQL root şifresi `config/stackport.json` içinde düz metin tutulur (yerel geliştirme; dosya 0600). Kullanıcıya bu söylenir.
- Config yazımları atomik + yedekli; her başlatma öncesi config doğrulama.
- Tek örnek (single-instance): ikinci açılış mevcut pencereyi öne getirir.

### 4.11 Sistem doctor

Bulgu → açıklama → tek tıkla düzeltme (varsa): port çakışması (sahip süreç), `/etc/resolver/<tld>` eksik/başka içerik (Herd/Valet kalıntısı), DNS çözümleme testi, CA güven durumu, Firefox policy, PATH bloğu, yetim/yabancı süreçler, disk alanı, eski araç kalıntıları (FlyEnv `~/Library/FlyEnv`, `.zshrc` satırları, `com.flyenv.helper` daemon; Homebrew `dnsmasq`/`nginx`/`mysql` servisleri; `/Applications/Herd.app`), MySQL crash-recovery işaretleri, sertifika süresi.

Plan 06 ekleri: "nginx çalışıyor ama HTTPS portu dinlenmiyor" (sahip süreçle), "`config/sites.json` okunamıyor" ve "`~/.zshrc` bloğu bozuk" bulguları. Başka araçların kalıntıları (FlyEnv, Herd, Valet, ServBay, MAMP, XAMPP, çalışan Homebrew servisleri) **çalıştırılacak komutla birlikte raporlanır, StackPort bunları asla kendisi çalıştırmaz**. Sertifika bitişi tek tıkla düzeltme olmadan raporlanır (yenileme SSL sayfasındadır) — ama **her bulgu ya bir düzeltme ya da bir gezinti hedefi** (`link`: `/ssl`, `/dns` gibi uygulama içi rota) taşır; hiçbir bulgu çıkmaz sokak değildir. Doctor, StackPort klasörünün dışındaki hiçbir şeyi mevcut ayrıcalıklı resolver betiği ve mevcut keychain/Firefox komutları dışında bir yolla değiştirmez.

**Uygulandığı hâli (Plan 06):**

- Tel tipi `SystemDoctorReport`'tur (Task 8 kararı Q1); site doctor'ının `DoctorReport`'u adını korur. İkisi yalnızca `Severity`'yi paylaşır, `FixResult` protokolü paylaşılmaz (ruling P2 — Plan 05 backlog'unun bu maddesine verilen cevap "hayır"dır). Rapor **22 kontrol** (`CheckId`) ve **8 tek tıkla düzeltme** (`FixId`: `installResolvers`, `trustCa`, `applyFirefoxPolicy`, `enablePath`, `startDns`, `restartDns`, `restartNginx`, `stopProcess`) taşır; her isteğe bağlı alan telde açık `null`'dır.
- **"Yetim süreç" dar tanımlıdır**: çalıştırılabilir dosyası `<kök>/services/` altında olacak (çekirdekten `proc_pidpath`, yedeği `ps -o comm=`; ikisi de canonicalize edilip bileşen bileşen karşılaştırılır) VE dosya adı denetlenen üç daemon'dan biri olacak (`nginx`, `php-fpm`, `mysqld`) VE supervisor'ın kendi pid'i olmayacak. Shim üzerinden çalışan bir `php artisan queue:work` böylece tek tıkla SIGTERM alamaz. `stopProcess` tıklandığında gerçekler **yeniden toplanır**; pid artık bu tanıma uymuyorsa `Conflict` ("Süreç artık bu durumda değil; yeniden tara") döner. Arayüz ayrıca yalnızca bu düzeltme için bir onay penceresi sorar. Tek SIGTERM gönderilir, SIGKILL'e yükseltme yoktur — sonucu bir sonraki tarama söyler.
- **Her bulgu ya bir düzeltmeye ya bir uygulama içi rotaya (`link`) götürür**; belgelenmiş istisnalar `diskLow` ve `firewall`'dur (ikisi de yalnızca anlatır). Arayüz `link` için bir rota beyaz listesi uygular (`inAppLink`): router'ın tanımadığı bir rota sessizce düşer, yanlış yere götüren düğme çizilmez. Başka araçların kalıntılarında (`leftover`) komutu olmayan satırlar (uygulama paketleri) bugün üçüncü bir çıkmaz sokaktır — Plan 07 ya `open -R <yol>` verir ya da istisnaya yazar.
- Doctor'ın birim testleri **hermetiktir**: `brew` ve Firefox uygulama yolu `system_root` üzerinden türetilir, testler gerçek makinenin portlarını/Homebrew'unu/Firefox'unu okumaz. Geriye kalan iki gerçek FS/komut teması (`ssl::firefox::read_policy`'nin kendi `installed` hesabı — doctor bunu atar — ve `port_facts`'in gerçek `lsof`'u) Plan 07'nin `CommandRunner` dikişine bırakıldı.

### 4.12 Kaldırma

Ayarlar → Kaldır: servisleri durdur → resolver dosyalarını sil (admin) → CA güvenini kaldır (`security remove-trusted-cert` + `delete-certificate`) → Firefox policy'yi geri al → LaunchAgent'ı kapat → `.zshrc` bloğunu sil → `app.json` ve uygulama loglarını sil → kök klasörde `www/` hariç her şeyi sil (varsayılan) veya her şeyi sil (yazarak onay) → kullanıcıya `.app`'i çöpe atmasını söyle. Plan 06 kararları: CA adımı yalnızca diskteki sertifikayı değil, keychain'de kalan **her** gerçek StackPort kök sertifikasını kaldırır (`ssl::keychain::keychain_fingerprints` — yalnızca CN + O tam eşleşen, kendinden imzalı CA'lar); `www/` klasörünü de silmek için yazılacak ifade **`StackPort`**'tur (kök klasörün adı; dilden bağımsız); adım listesi hiçbir şey yapılmadan önce gösterilir ve açık onay ister; her adım sonucunu iş sistemi ve `uninstall:step` olayıyla bildirir, başarısız bir isteğe bağlı adım kalanını durdurmaz ve asla "başarılı" diye raporlanmaz; kök klasör yolu kaldırmadan önce makul bir StackPort kökü olduğu doğrulanır (`/`, `/Users`, `/Applications` gibi yollar asla boşaltılmaz).

**Uygulandığı hâli (Plan 06):**

- **Sıra.** `StopServices` her zaman planlanır ve caller ne verirse versin **her zaman ilk** çalışır (onay penceresiyle başlangıç arasında kalkmış bir servisin altından kökü silmek, başarısız bir kaldırmadan kötüdür); durdurma bitmediyse `RemoveRoot` reddedilir. Planlanan sıra spec'in yukarıdaki cümlesinden bir noktada ayrılır: `RemoveRoot` StackPort'un kendi iki klasöründen **önce** gelir (`… → RemovePathBlock → RemoveRoot → RemoveAppSupport → RemoveAppLogs`), çünkü `app.json` uygulamanın kökü yeniden bulmasını sağlayan işaretçidir — kök silinemediyse o dosya yerinde kalmalı ve kaldırma yeniden denenebilmelidir; bu durumda iki klasör adımı `Skipped` olur. (`StepId`'in bildirim sırası koşu sırası değildir; `plan.rs` bunu yazar.)
- **Beş yürütme koruması, bu sırayla** (`uninstall::run_steps::remove_root_in`): yazılan onay ifadesi (`validate_options`, komut katmanında da denetlenir) → sözlüksel şekil `plausible_root(root, home)` (mutlak, ≥ 3 bileşen, ev klasörünün kendisi değil ve onun üst klasörü değil; `home` **her zaman parametredir**, `uninstall/` içinde hiç okunmaz) → sembolik bağ/klasör-değil reddi (canonicalize edilmez: etmek, silmeyi onay penceresinin göstermediği bir hedefe sessizce çevirirdi) → `(dev, ino)` kimliğiyle ev klasörü karşılaştırması → StackPort şekli (`config/stackport.json` ya da yerleşim klasörlerinin tamamı). Ayrıca çalışma başlamadan, onay ekranındaki kök ile makinedeki kök karşılaştırılır; ayrılarsa hiçbir şey yapılmaz.
- **`www/`** varsayılan olarak korunur; silinmesi için kutuya tam olarak **`StackPort`** yazılmalıdır (kök klasörün adı, dilden bağımsız). Karşılaştırma iki tarafta da kırpılır, `www` adı büyük/küçük harf duyarsız eşleşir.
- **İptal edilen yönetici şifresi** `Failed` değil `Skipped`'dır ve resolver dosyalarının yerinde kaldığını söyler.
- **Tek seferlik.** `guard_uninstall_can_start` yalnızca ikinci bir kaldırmayı değil, **herhangi bir iş çalışırken** kaldırmayı reddeder ("Kaldırma zaten çalışıyor" / "Bir iş çalışırken kaldırma başlatılamaz"); aynı koruma `settings_uninstall_plan` ve `settings_rerun_setup` için de geçerlidir.
- **Koşu sites kilidi altındadır** (`run_all_under_sites_lock`): dialog artık "Gizle" ile kapanabildiği için kullanıcı boşaltılan kökte site ekleyebiliyordu; `configure_all` `RemoveRoot`'un sildiği dosyaların aynısını yeniden üretir. Kaldırma sonlu bir iştir, süresince her site mutasyonunu engellemek doğru anlamdır.
- **Başarılı `RemoveRoot` sonrasında `clear_runtime`** çalışır: aksi halde kullanıcı dialogu kapatıp herhangi bir ayarı değiştirdiğinde silinen kökün altında `config/` yeniden doğuyordu.
- **Arayüz.** Koşu Modal'ın değil store'un içindedir: dialog kapansa bile adım sonuçları kaybolmaz. Koşu sürerken dialog kapatılamaz (Escape/scrim/kapat yok), bunun yerine **"Gizle"** vardır; sayfada kalıcı bir "Kaldırma çalışıyor…" şeridi ve **"Göster"** durur. Bir koşu, adımlardan biri `Failed` ise **ya da** işin kendi durumu `succeeded` değilse (iptal/zaman aşımı) başarısız sayılır — "tamamlandı" yazılmaz. Başarısız bir koşunun kapanış metni `.app`'i çöpe atmayı söylerken **kalan klasörü adıyla anar** ("Ayrıca kalan klasörü elle sil: `<yol>`"), çünkü koruma 5 yarım kalmış bir kökü bilerek reddeder ve kullanıcının onu elle silmesi gerekir.

## 5. Kod mimarisi

### 5.1 Depo yerleşimi

```
StackPort/
├── CLAUDE.md, README.md, docs/superpowers/{specs,plans}/
├── package.json, pnpm-lock.yaml, vite.config.ts, tsconfig.json, index.html, eslint.config.js, .prettierrc
├── src/                                  # React + TS (View + Controller)
│   ├── main.tsx, app/{App.tsx, router.tsx, providers.tsx, layout/}
│   ├── components/{Button,Card,Badge,StatusDot,Switch,Table,Modal,Toast,Tabs,Field,CodeEditor,LogViewer,JobPanel,EmptyState}/  (her biri .tsx + .module.css)
│   ├── features/{setup,dashboard,services,php,nginx,mysql,sites,ssl,dns,logs,settings,doctor}/
│   ├── stores/{services.ts, sites.ts, jobs.ts, settings.ts, ui.ts}
│   ├── lib/{ipc.ts, events.ts, format.ts, validation.ts}
│   ├── i18n/{index.ts, tr.ts, en.ts}
│   ├── styles/{tokens.css, global.css, reset.css}
│   ├── types/{services.ts, sites.ts, jobs.ts, settings.ts, errors.ts}
│   └── test/{setup.ts, mocks.ts}
└── src-tauri/
    ├── Cargo.toml, tauri.conf.json, Info.plist (`LSUIElement = true`), capabilities/default.json, icons/ + icons/tray/{running,partial,stopped}@2x.png (Dock simgesi çalışma zamanında `set_activation_policy` ile yönetilir: pencere görünürken Regular, gizliyken Accessory)
    ├── resources/{manifest.json, templates/, scripts/}
    └── src/
        ├── main.rs, lib.rs, app/{mod,window,quit,notify,appmenu,updates}.rs
        ├── commands/{mod.rs, setup.rs, system.rs, packages.rs, services.rs, php.rs, nginx.rs, mysql.rs, sites.rs, ssl.rs, dns.rs, logs.rs, settings.rs, jobs.rs}
        ├── core/{paths.rs, config.rs, errors.rs, events.rs, state.rs, jobs.rs, fsx.rs (atomik yazma/yedek), validate.rs}
        ├── services/{mod.rs, registry.rs, traits.rs, php.rs, nginx.rs, mysql.rs, phpmyadmin.rs, composer.rs, node.rs, cacert.rs, dns.rs, updates.rs, series.rs}
        ├── installer/{manifest.rs, manifest_validate.rs, catalog.rs, catalog_fetch.rs, download.rs, verify.rs, extract.rs, build.rs, steps.rs, quarantine.rs, install.rs, update.rs, remove.rs}
        ├── process/{supervisor.rs, child.rs, pidfile.rs, ports.rs, signals.rs, health.rs, orphans.rs}
        ├── sites/{model.rs, store.rs, detect.rs, doctor.rs, envfile.rs, permissions.rs}
        ├── nginx/{conf.rs, vhost.rs, validate.rs}
        ├── php/{ini.rs, fpm.rs}
        ├── mysql/{init.rs, admin.rs (şifre, veritabanları), cnf.rs}
        ├── ssl/{ca.rs, leaf.rs, keychain.rs, firefox.rs}
        ├── dns/{server.rs, resolver.rs}
        ├── privileged/{runner.rs, scripts.rs}
        ├── shell/{shims.rs, path.rs}            # path.rs ~/.zshrc ve ~/.bash_profile'daki işaretli bloğu yönetir
        ├── tray/{mod,model,ids,state,labels,menu,icon,actions}.rs
        ├── doctor/{mod,finding,fixes}.rs + doctor/facts/ ve doctor/checks/ (aile başına dosya: network, trust, shell, processes, leftovers, storage)
        ├── settings/{mod,consequences,apply}.rs    # port/TLD değişikliklerinin sonuçları: saf planlayıcı + uygulayıcı
        ├── uninstall/{mod,plan,run}.rs
        └── autostart.rs
```

**Uygulandığı hâli (Plan 06):** Dock politikası kararı *yedek çözüm* değil, uygulanan çözümdür (Task 9/10 kararı Q1): `src-tauri/Info.plist` `LSUIElement = true` taşır — süreç accessory olarak başlar, bu yüzden `--hidden` oturum açılışında Dock'ta bir kare bile görünmez — ve `app/window.rs` her `show()` çağrısından hemen önce `ActivationPolicy::Regular`, tepsiye gizlenirken `Accessory` uygular. `tauri dev` paketsiz çalıştığı için plist okunmaz ve Regular başlar; bu fark bilinçlidir (CLAUDE.md §8). Ağaçtaki gerçek yerleşimde ayrıca: `app/lifecycle.rs` (run-loop olayları), `commands/{app,doctor,doctor_fix,settings_view,settings_save,settings_uninstall,services_verbs,sites_view,sites_doctor,sites_env,sites_fixes,ssl_sites}.rs`, `core/{restartflag,scratch,logpaths,logtail}.rs`, `services/node.rs`, `uninstall/run_steps.rs` ve `src/components/{Modal,PageHeader,Tabs}/` bulunur.

### 5.2 IPC yüzeyi (komutlar ve olaylar)

Komutlar (`commands/`), hepsi `Result<T, AppError>`:

- `setup`: `get_state`, `choose_root`, `create_root`, `skip_step(step)` (adımlar kendi komutlarıyla tamamlanır: `dns_install_resolvers`, `ssl_trust_ca`), `finish`.
- `system`: `info` (macOS, mimari, CLT, disk), `doctor_run`, `doctor_fix(id)`, `open_url`, `reveal(path)`, `open_terminal(site_id)` (webview'dan yol değil site kimliği gelir; klasör backend'de çözülür).
- `packages`: `catalog`, `install(id, version)` → job id, `update(id, version)` → job id (yalnızca `catalog`ın `updates` listesinde önerilen bir sürüm; §4.5.2), `uninstall(id, version, purge_data)`, `remove_replaced` (§4.5.4), `dismiss_series(id, series)` (§4.5.3), `install_from_file(id, path)`.
- `services`: `list`, `start(id)`, `stop(id)`, `restart(id)`, `reload(id)`, `start_all`, `stop_all`, `set_autostart(id, bool)`, `log_tail(id, n)`.
- `php`: `get_settings(v)`, `save_settings(v, form)`, `read_ini(v)`, `write_ini(v, text)`, `get_fpm(v)`, `save_fpm(v, form)`, `extensions(v)`, `set_default_cli(v)`.
- `nginx`: `get_settings`, `save_settings`, `read_file(name)`, `write_file(name, text)`, `test`, `render_site(id)`.
- `mysql`: `status`, `connection_info`, `change_root_password(old, new)`, `reset_root_password(new)`, `databases`, `create_database(name)`, `drop_database(name)`, `read_cnf`, `write_cnf(text)`.
- `sites`: `list`, `pick_folder`, `detect(path)`, `add(form)`, `update(id, form)`, `remove(id)`, `doctor(id)`, `doctor_fix(id, check)`, `env_preview(id)`, `env_apply(id, changes)`.
- `ssl`: `status`, `trust_ca` (CA yoksa üretir), `untrust_ca`, `apply_firefox_policy`, `remove_firefox_policy`, `renew_site(id)` (Plan 05), `regenerate_ca`.
- `dns`: `status` (servis durumu + TLD başına çözümleyici durumu), `install_resolvers`, `add_tld(tld)`, `remove_tld(tld)`, `test(host)`.
- `logs`: `sources`, `read(source, offset, limit)`, `follow(source)` → Channel (v1'de arayüz `read` ile yoklar; Channel Plan 07 kararı), `clear(source)`. Log kaynağı normal bir dosya olmalıdır (sembolik bağ, FIFO, klasör reddedilir). Plan 06: döndürülmüş uygulama logları `app:<dosya adı>` kimliğiyle listelenir.
- Plan 06 IPC ekleri: `settings` → `view`, `preview(patch)` (kaydetmeden önce sonuç listesi), `update(patch)` artık `{ view, consequences, applied, pending }` döner (önce atomik kayıt, sonra sonuçlar; yönetici şifresi isteyen en sonda; iptal edilen `pending` kalır), `set_login_item`, `set_path_integration`, `rerun_setup`, `uninstall_plan(options)`, `uninstall(options)`; `doctor` → `run`, `fix(fix, key)` (her `Finding` isteğe bağlı bir `link` rotası taşır); `app` → `show_window`, `quit`. `settings_get` MySQL root şifresini maskeler, `settings_update` onu reddeder. `source` bir yol değil **kaynak kimliğidir** (`app`, `runtime:<id>:<dosya>`, `site:<id>:access|error|laravel`): bir sitenin `laravel.log` dosyası StackPort kökünün dışında durur ve ona yalnızca kayıtlı bir kimlik üzerinden ulaşılır (Plan 05 kararı).
- `settings`: `get`, `update(patch)`, `set_login_item(bool)`, `set_path_integration(bool)`, `uninstall(options)`.
- `jobs`: `list`, `cancel(id)`, `subscribe(id)` → Channel.

Olaylar (Rust → UI) — **uygulandığı hâli (Plan 06)**, `core/events.rs` ile birebir: `service:status { id, state, pid, message }`, `job:update { id, status, progress, line? }`, `sites:changed`, `settings:changed`, `packages:changed`, `app:error` (arkasında komut olmayan hata — boot dizisi, autostart; serileşmiş `AppError`, arayüzde toast), `uninstall:step` (serileşmiş `StepResult`). Taslaktaki `doctor:changed` ve `tray:action { action }` **yazılmadı**: Doctor sayfası raporu istek üzerine yeniden çalıştırır, tepsi ise `commands/services_verbs.rs`'i doğrudan çağırır (tek dizi, tek yer — Task 9/10 kararı Q5), bu yüzden arayüze geri dönen bir tepsi olayı gerekmez.

### 5.3 Veri modelleri (özet)

```jsonc
// ~/Library/Application Support/com.aysimapos.stackport/app.json — kök klasör işaretçisi (uygulama kökü buradan bulur)
{ "rootPath": "/Applications/StackPort" }

// config/stackport.json (Plan 01 ile uygulanan gerçek şema; eksik alanlar varsayılanla yüklenir)
{ "version": 1, "language": "tr", "theme": "system", "windowMode": "maximized",
  "startHidden": true, "loginItem": false,
  "ports": { "http": 80, "https": 443, "mysql": 3306, "dns": 35353 },
  "tlds": ["test"], "defaultPhp": "8.4", "pathIntegration": false,
  "services": { "nginx": { "autostart": true }, "php-8.4": { "autostart": true }, "mysql-8.4": { "autostart": true }, "dns": { "autostart": true } },
  "mysql": { "activeVersion": "8.4", "rootPassword": "" },
  "restartPolicy": { "enabled": true, "maxRestarts": 3, "windowSeconds": 120 },
  "setup": { "completed": true, "packages": "done", "dns": "pending", "ssl": "pending", "path": "pending", "autostart": "pending" },
  "seenSeries": { "php": ["8.2", "8.3", "8.4", "8.5"], "node": ["24"] } } // null: henüz liste kaydedilmedi (§4.5.3)

// config/sites.json
{ "version": 1, "sites": [ { "id": "acmestore", "name": "AcmeStore", "domain": "acmestore.test", "aliases": [],
  "path": "/Applications/StackPort/www/acmestore", "publicPath": "public", "kind": "laravel",
  "php": "8.4", "ssl": true, "forceHttps": true, "maxBodySize": "256m", "createdAt": "2026-09-16T12:00:00Z" } ] }
// sites.json notları (Plan 05 kararı): her isteğe bağlı alanın varsayılanı vardır (aliases: [], publicPath: "",
// php: null = varsayılan seri, ssl: true, forceHttps: true, maxBodySize: "256m"). StackPort okuyamadığı bir
// sites.json üzerine asla yazmaz ve ona göre iş yapmaz: bozuk JSON ya da çalışan sürümden yeni bir "version"
// ConfigInvalid döner; dosya olduğu gibi kalır (yedeği bile alınmaz). Yüklemede her satır yeniden doğrulanır
// (id [a-z0-9-] ve benzersiz, alan adları, maxBodySize, publicPath, nginx'in kabul etmediği karakterler,
// StackPort kökünün içinde ama www/ dışında bir yol) — geçersiz satır, kaydı ve alanı adlandıran ConfigInvalid'dir;
// TLD üyeliği ve klasörün varlığı yüklemede denetlenmez (taşınmış klasör doctor bulgusudur). createdAt UTC'dir.

// resources/manifest.json
{ "version": 1, "packages": { "php": { "versions": [ { "version": "8.4.28", "default": true, "assets": { "cli": { "url": "...", "sha256": "..." }, "fpm": { "url": "...", "sha256": "..." } } } ] },
  "nginx": { "versions": [ { "version": "1.30.9", "build": { "nginx": {...}, "pcre2": {...}, "zlib": {...}, "openssl": {...} } } ] },
  "mysql": { "versions": [ { "version": "8.4.13", "series": "8.4", "lts": true, "url": "...", "sha256": "..." } ] },
  "phpmyadmin": {...}, "composer": {...}, "node": {...}, "cacert": {...} } }
```

Rust tarafındaki DTO'lar `serde(rename_all = "camelCase")` ile bu şemaya birebir eşlenir; `src/types/` aynı isimleri kullanır.

### 5.4 Frontend mimarisi

- Kabuk: kenar çubuğu (Panel, Servisler, PHP, Nginx, MySQL, Siteler, DNS, SSL, Loglar, Ayarlar, Doctor) + içerik. Servis satırları durumlarını kendi işaretiyle taşır; altta iş kuyruğu, çalışan iş varsa ilerlemesiyle görünür. `titleBarStyle: Overlay` ile trafik ışıkları kenar çubuğunun içindedir. ⌘K hızlı komut penceresini açar: sayfaya git, siteyi aç, servis başlat/durdur/yeniden başlat; kaydedilmemiş taslak uyarısı burada da geçerlidir.
- Durum: zustand store'ları IPC olaylarıyla güncellenir; komut çağrıları `lib/ipc.ts` üzerinden; hata nesneleri `{kind, message, hint}` toast + satır içi mesaj olarak gösterilir.
- Tasarım dili: uygulama nötr, rengi servisler taşır. Zemin ve metin soğuk gri/mürekkep tonlarıdır; DNS gök mavisi, Nginx kobalt, PHP mor, MySQL amber, SSL gül rengidir ve bu renkler her ekranda aynı servisi gösterir. Birincil düğme mürekkep, seçim/odak/anahtar/bağlantı kobalttır. Durum renkleri (yeşil/sarı/kırmızı/gri) yalnızca küçük işarettedir ve her zaman metinle birlikte gelir. Yazı tipi sistem yazı tipidir (SF Pro); monospace yalnızca yol, komut, log ve config metnindedir. Etiketler cümle düzenindedir, büyük harfli etiket kullanılmaz.
- 2026-12-31 yeniden tasarım (2026-09-19 petrol görünümünün yerine geçer): düzen macOS Sistem Ayarları mantığındadır. İçerik, kenar çubuğunun yanında tek bir yüzeydir; bölümler başlık + ince çizgili satır grubudur, gölge yalnızca açılan katmanlarda (diyalog, bildirim, iş paneli, komut penceresi) vardır. Form alanlarında etiket ve açıklama solda, kontrol sağdadır; dar kapta alt alta gelir. Tek vurgulu parça koyu mürekkep zemindeki istek rotasıdır; kurulum sihirbazı adımlarını aynı rota çizgisiyle gösterir, uygulama ikonu ve DMG aynı paleti kullanır. Ortak satır, form ve kod kutusu stilleri `src/styles/patterns.module.css` dosyasındadır, sayfa modülleri oradan `composes` eder. Renkler `light-dark()` ile tek yerde tanımlanır (`src/styles/tokens.css`). Açık/koyu/sistem teması, klavye odağı, azaltılmış hareket ve 1024×680 pencere desteklenir. IPC ve servis davranışları değişmez.
- Editör: CodeMirror 6 (`legacy-modes/nginx`, `properties`), tema token'larına uyumlu; kaydetmeden çıkışta uyarı.

## 6. Hata yönetimi ve kenar durumları

| Senaryo | Davranış |
|---|---|
| Port 80/443/3306 dolu | Başlatmadan önce bind denemesi; sahibi `lsof` ile bulunur; "X (pid) kullanıyor" + öneri; servis `Failed` durumuna geçer ve kartta sahibin adı/pid'i mesaj olarak gösterilir (yeniden başlatma politikası ön kontrol hatalarında devreye girmez; Plan 02 kararı — `Stopped` yerine `Failed`, kullanıcı hatayı kartta görsün diye). |
| İndirme kesildi / internet yok | Yarım dosya silinir, job `Failed` + "Tekrar dene"; önbellekteki doğrulanmış arşiv varsa indirme atlanır. |
| sha256 uyumsuz (upstream dosyayı değiştirmiş) | Kurulum durur, beklenen/gerçek hash gösterilir; "Dosyadan kur" kaçış yolu; manifest güncellenmesi gerektiği söylenir. |
| Nginx derlemesi başarısız | Job logunun tamamı görünür; `tmp/build` korunur (inceleme); CLT eksikse `xcode-select --install` yönlendirmesi. |
| Kullanıcı admin diyaloğunu iptal etti | `AdminCancelled`: adım "atlandı" olarak işaretlenir, `.localhost` alternatifi anlatılır, sonradan tekrar denenebilir. |
| Keychain diyaloğu iptal | CA güvenilmemiş olarak kalır; siteler HTTP'de çalışır; SSL ekranı "güven" düğmesini gösterir. |
| Firefox kapalı/yok | Policy adımı atlanır; Firefox yüklendiğinde doctor önerir. |
| Uygulama çökmüş, servisler yetim kalmış | Açılışta pid dosyaları + exe yolu doğrulaması ile devralma; devralınamayanlar doctor'da "durdur" seçeneğiyle. |
| MySQL beklenmeyen kapanma | `Failed` + `mysql-error.log` kuyruğu; sonraki başlatmada crash recovery uyarısı; SIGKILL yalnızca zaman aşımında. |
| Root şifresi unutuldu | "Şifre sıfırla": durdur → `--init-file` ile `ALTER USER` → normal başlat → pma config güncelle. |
| Geçersiz php.ini / nginx.conf / my.cnf | Kaydetme öncesi doğrulama; hata ham çıktıyla; eski dosya korunur; servis çalışmaya devam eder. |
| Site klasörü taşındı/silindi | Site kartı "klasör bulunamadı" durumunda; nginx vhost `root` eksikse `nginx -t` başarısız olmaz ama 404 verir → doctor uyarır. |
| Aynı domain / geçersiz hostname | Form doğrulaması; TLD listede değilse "önce TLD ekle" bağlantısı. |
| PHP sürümü kaldırılırken sitelerde kullanılıyor | Aynı serinin kurulu başka bir sürümü kalmıyorsa engellenir; siteleri başka sürüme taşıma önerisi. |
| TLD kaldırılırken sitelerde kullanılıyor | `Conflict`: siteler alan adlarıyla listelenir; yönetici şifresi hiç sorulmaz. Aynı koruma `settings_update` üzerinden gelen TLD listesi değişikliklerinde de çalışır. |
| `sites.json` okunamıyor (bozuk JSON / daha yeni `version`) | `ConfigInvalid`; dosya değiştirilmez; ekleme/düzenleme/silme başlamadan durur; `configure_all` çekirdek dosyaları üretir ama `config/nginx/sites/20-*.conf` ve `<id>.custom/` klasörlerine dokunmaz, sertifika yenilemez — çalışan nginx sitelere hizmet vermeye devam eder; Siteler ekranı boş liste yerine hatayı gösterir, "Site ekle" pasiftir. |
| Sertifika süresi doldu | Açılışta otomatik yenileme; nginx reload; başarısızsa SSL ekranı uyarır. |
| Tarayıcı DoH açık, `.test` çözülmüyor | DNS ekranı testi + tarayıcıya özel talimat; `.localhost` önerisi. |
| Disk dolu | Kurulum öncesi boş alan kontrolü (paket boyutunun 3 katı). |
| macOS uygulama güvenlik duvarı açık | Doctor açıklar; nginx için "İzin ver" diyaloğu beklenir. |
| İkinci StackPort örneği | single-instance: mevcut pencere öne gelir **ve Dock simgesi geri döner** (etkinleştirme politikası Regular'a alınır). |
| `sites.json` okunamıyor (uygulama kabuğu) | Sistem doctor bir hata bulgusu gösterir, tepsi menüsünde "Site listesi okunamadı" satırı çıkar, kaldırma akışı bundan etkilenmez. |
| `--hidden` ile açılış ama kurulum tamamlanmamış | Pencere yine gösterilir (sihirbaz). |
| Kök klasör bulunamıyor (silinmiş/taşınmış) | Kurtarma ekranı: yeniden seç veya sihirbazı baştan çalıştır. |
| Başka araçların kalıntıları | Doctor listeler; StackPort hiçbirini silmez (bkz. 7). |

## 7. Başka araçların kalıntıları

Doctor; Herd, Valet, ServBay, FlyEnv, MAMP, XAMPP ve Homebrew servislerinden kalan dosya ve süreçleri listeler. StackPort bunları silmez: yönetici yetkisi isteyen temizlik için kullanıcıya kendi terminalinde çalıştıracağı komutu gösterir.

## 8. Test stratejisi

- Rust birim testleri (temp kök dizinde): şablon üretimi (nginx/vhost/php.ini/my.cnf) — beklenen çıktılarla snapshot; ini/cnf form ↔ dosya dönüşümü; manifest ayrıştırma; DNS paket kodlama (simple-dns ile gerçek sorgu/yanıt); pidfile ve yetim mantığı (sahte süreçler `sleep` ile); port kontrolü; sertifika üretimi (rcgen → SAN/EKU doğrulama); atomik yazma ve yedek rotasyonu; site algılama (sahte Laravel ağacı); `.env` düzenleme; zshrc blok ekleme/kaldırma; domain doğrulama; arşiv açmada `..` reddi.
- Rust entegrasyon (`#[ignore]`, `STACKPORT_IT=1`): gerçek php-fpm/nginx/mysqld ile başlat-sağlık-durdur döngüsü, nginx derlemesi, MySQL init + şifre değiştirme, DNS + resolver testi.
- Frontend (Vitest + RTL + `mockIPC`): store'lar, sihirbaz akışı, servis kartı eylemleri, site formu doğrulaması, editör kaydetme hattı, i18n eksik anahtar testi.
- Manuel doğrulama listesi (her fazın sonunda `pnpm tauri dev` / `tauri build --debug` ile): tray davranışı, gizli başlatma, kapatınca gizlenme, çıkışta servislerin durması, tarayıcıda `https://acmestore.test`, phpMyAdmin düğmesi, oturumda başlatma.

## 9. Uygulama aşamaları (plan için)

0. Araç zinciri (rustup, Node, pnpm), `create-tauri-app` iskeleti, lint/format/test altyapısı, tasarım token'ları, i18n iskeleti, `Info.plist`, capabilities.
1. Çekirdek: `core/` (paths, config, errors, events, jobs, fsx), `installer/` (manifest, download, verify, extract, quarantine), PHP paketi (indir/yerleştir/config/shim). **Spike:** static php-fpm'in macOS 27'de çalışması.
2. Süreç yönetimi: `process/` supervisor, php-fpm runtime, nginx kaynak derlemesi (`installer/build.rs`), nginx runtime + default server + phpMyAdmin sitesi. **Spike:** nginx derlemesi macOS 27/clang 21 ile.
3. MySQL: kurulum, init, runtime, sağlık, şifre değiştirme/sıfırlama, veritabanı işlemleri, my.cnf. **Spike:** mysqld 8.4 macOS 27'de.
4. DNS + SSL: DNS sunucusu, resolver (privileged), CA/leaf, keychain, Firefox policy.
5. Siteler: model, algılama, vhost üretimi, sertifika, Laravel doctor, `.env` yardımcısı, Composer paketi + `bin/composer` shim'i (doctor'ın `composer install` düzeltmesi buna ihtiyaç duyar; Plan 05 kararı).
6. Arayüz: tüm ekranlar, editörler, loglar, iş paneli, sihirbaz (frontend-design ile).
7. Tray, autostart, pencere davranışı, çıkış semantiği, single-instance.
8. Ayarlar, PATH entegrasyonu (`~/.zshrc` bloğu), Node.js, sistem doctor, kaldırma.
9. Sertleştirme: kenar durum testleri, entegrasyon testleri, performans (boşta CPU ~%0, bellek), dokümantasyon.

## 10. Varsayımlar

- UI Türkçe; kod/yorum/commit İngilizce.
- Kök klasör `/Applications/StackPort`; uygulama `StackPort.app` olarak `/Applications`'a kopyalanır.
- DMG'yi `pnpm dmg` üretir: önce `tauri build` ile `.app`, sonra `scripts/make-dmg.sh` (`scripts/dmg/*.swift`). Tauri'nin kendi DMG adımı kullanılmaz (`bundle.targets` yalnızca `app`), çünkü pencere düzenini AppleScript ile Finder'a kaydettirir ve Finder bazen arka planla ikon boyutunu kaydetmez; derleme yine de başarılı görünür. Bizim betiğimiz düzeni (`.DS_Store`) kendisi yazar, paketlenen imajı açıp içeriğini karşılaştırır ve arka plan bağlantısının o imajın kendi dosyasına çıktığını denetler (aynı adlı eski bir DMG takılı kalmış olsa bile).
- DMG penceresi: pencere boyutu ve ikon konumlarının tek kaynağı `tauri.conf.json` → `bundle.macOS.dmg`'dir. `scripts/make-dmg.sh background` arka planı bu değerlerden çizer (Panel'deki istek yolunun görünümü; 2x, 144 dpi) ve geometriyi PNG'ye damgalar; `src-tauri/tests/dmg_layout.rs` ikisi ayrışırsa düşer. Finder ikon adını zemine bakmadan siyah ya da beyaz yazar, bu yüzden adların altında ikisinin de okunduğu orta tonda bir etiket vardır.
- MySQL root şifresi başlangıçta boş.
- Gömülü manifest sürümleri uygulama derlenirken sabitlenir; kullanıcı yeni sürümleri yeniden derlemeden çevrimiçi katalogdan alabilir (§4.5.1). Uzak manifeste ulaşılamadığında katalog gömülü manifestle çalışır.
- Xdebug v1'de yok (hazır static-php derlemelerinde bulunmuyor).
- Uygulama imzasız/ad-hoc çalışır; site klasörleri kök klasör altında olduğundan TCC uyarısı beklenmez. Kullanıcı `~/Documents` altındaki bir klasörü site yaparsa macOS bir kez "Belgeler klasörüne erişim" sorar.
