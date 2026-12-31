<div align="center">

<img src="docs/brand/app-icon-1024.png" width="112" alt="StackPort uygulama simgesi">

# StackPort: Mac için yerel Laravel ve PHP geliştirme ortamı

[English](README.md) | **Türkçe**

[macOS için indir](https://github.com/AysimaPos/StackPort/releases/latest) | [Kurulum](#kurulum) | [Laravel projesi ekle](#laravel-projesi-çalıştırma) | [Sorun giderme](#sorun-giderme) | [Sık sorulan sorular](#sık-sorulan-sorular)

</div>

StackPort; Laravel, PHP ve statik siteleri kendi bilgisayarında çalıştıran ücretsiz ve açık kaynaklı bir Mac uygulamasıdır. Nginx'i, PHP 8.2 ile 8.5 arasındaki sürümleri, MySQL'i ve phpMyAdmin'i kurup yönetir. Her projeye `https://acmestore.test` gibi, tarayıcının güvendiği HTTPS'li bir adres verir. Her şey tek klasörde durur, hiçbir servis root yetkisiyle çalışmaz ve site sayısında sınır yoktur.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/dashboard-dark-tr.png">
  <img src="docs/screenshots/dashboard-light-tr.png" alt="macOS'ta StackPort paneli: yerel Laravel sitesi için DNS, Nginx, PHP 8.3 ve MySQL çalışıyor">
</picture>

## Neler var?

| Bileşen | Sürümler | StackPort ne yapar? |
|---|---|---|
| **PHP-FPM** | 8.2, 8.3, 8.4, 8.5 | Birden çok sürümü yan yana çalıştırır, her site kendi sürümünü seçer |
| **Nginx** | güncel kararlı sürüm | Sitelerini standart portlardan HTTP ve HTTPS ile sunar |
| **MySQL** | 8.4 LTS | Veritabanı oluşturur ve siler, root şifresini değiştirir ya da sıfırlar |
| **phpMyAdmin** | 5.2 | Tek tıkla açılır, kendine ait yükleme sınırı vardır |
| **Composer** | 2 | Terminalde hazırdır, projenin PHP sürümünü kullanır |
| **Node.js** | 24 LTS, 26 LTS | Vite ve ön yüz derlemeleri için `node`, `npm` ve `npx` |
| **Yerleşik DNS** | | `.test` adreslerini Mac'inde yanıtlar, `/etc/hosts` dosyasına dokunmaz |
| **Yerel sertifika otoritesi** | | Her site için HTTPS sertifikası üretir ve yeniler |

Bunların yanında:

- **Menü çubuğu uygulaması.** Pencereyi açmadan servisleri başlatır, durdurur, yeniden başlatır; sitelerini ve phpMyAdmin'i açarsın.
- **Ayarlar arayüzde.** `php.ini`, PHP-FPM havuzu, `nginx.conf` ve `my.cnf` formla ya da metin olarak düzenlenir. Değişiklik uygulanmadan önce dosya denetlenir ve yedeği alınır.
- **Laravel Doctor.** `.env`, `APP_KEY`, `vendor`, klasör izinleri, PHP sürümü ve veritabanını denetler, birçok sorunu tek tıkla düzeltir.
- **Sistem Doctor.** Port çakışmalarını, DNS ve sertifika sorunlarını, arkada kalmış süreçleri ve dolan diski bulur.
- **Canlı loglar.** Nginx, PHP-FPM, MySQL ve `laravel.log` tek yerdedir.
- **Güncelleme senin kontrolünde.** Yeni PHP, Nginx ya da MySQL sürümü çıkınca StackPort haber verir. Sen Güncelle'ye basmadan hiçbir şey kurulmaz. Kullandığın sürüm de saklanır, istersen geri dönersin.
- **Türkçe ve İngilizce arayüz**, açık ve koyu tema. İlk açılışta Mac'inin dili kullanılır.

<img src="docs/screenshots/packages-tr.png" alt="StackPort paket sayfası: PHP 8.2 ile 8.5 arası, Nginx, MySQL, phpMyAdmin, Composer ve Node.js sürümleri">

## Gereksinimler

- Apple Silicon işlemcili bir Mac (M1 ya da daha yenisi). Intel Mac'ler desteklenmez.
- macOS 14 Sonoma ya da daha yenisi.
- Xcode Command Line Tools. Nginx kurulum sırasında Mac'inde derlendiği için gerekir. `xcode-select --install` komutuyla kurulur.
- Paketleri indirmek için internet bağlantısı.

## Kurulum

1. [Son sürüm](https://github.com/AysimaPos/StackPort/releases/latest) sayfasından `.dmg` dosyasını indir.
2. Dosyayı aç ve **StackPort**'u **Uygulamalar** klasörüne sürükle.
3. StackPort'u aç. Uygulama Apple tarafından onaylanmadığı için macOS ilk açılışta durdurur.
4. **Sistem Ayarları > Gizlilik ve Güvenlik** bölümüne git, sayfayı aşağı kaydır, **Yine de Aç** düğmesine bas ve onayla. macOS bu seçimi hatırlar. Aynı adımlar Apple'ın [destek sayfasında](https://support.apple.com/tr-tr/102445) da anlatılır.

İndirilen bir uygulamayı çalıştırmak istemezsen StackPort'u [kaynak kodundan derleyebilirsin](#kaynak-koddan-derleme).

### İlk açılış

Kısa bir sihirbaz her şeyi hazırlar:

1. **Kök klasör.** Servislerin, veritabanlarının ve projelerin duracağı yer. Varsayılanı `/Applications/StackPort` klasörüdür.
2. **Sistem hazırlığı.** Küçük bir dosya, macOS'un `.test` adreslerini bulmasını sağlar. Yönetici şifresi isteyen tek adım budur. Yerel sertifika otoritesi oturum açma anahtar zincirine, kullanıyorsan Firefox'a da eklenir. İkisini de atlayıp sonra yapabilirsin.
3. **Servisler.** Kurulacak paketleri ve sürümleri seç. Nginx, Mac'inde derlendiği için birkaç dakika sürer.
4. **Başlangıç.** StackPort'un oturumla birlikte açılıp açılmayacağını ve hangi servislerin başlayacağını seç.

## Laravel projesi çalıştırma

**Var olan bir proje**

1. **Siteler** sayfasını aç ve **Site ekle**'ye bas.
2. Proje klasörünü seç. Klasör `/Applications/StackPort/www` içinde ya da Mac'inde başka bir yerde olabilir.
3. StackPort Laravel'i tanır, `public` klasörünü kök yapar ve bir alan adı önerir. PHP sürümünü seçip kaydet.
4. **Tarayıcıda aç**'a bas.

Eksik bir şey varsa sitenin **Doctor** bölümü gösterir. `.env` yardımcısı `APP_URL` ve veritabanı ayarlarını senin için doldurabilir. Değiştireceği her satırı önce gösterir ve dosyanın yedeğini alır.

**Yeni bir proje**

Önce **Ayarlar**'dan terminal entegrasyonunu aç, sonra yeni bir terminal penceresinde şunları çalıştır:

```bash
cd /Applications/StackPort/www
composer create-project laravel/laravel acmestore
```

Ardından `acmestore` klasörünü Siteler sayfasından ekle.

**`.env` için veritabanı ayarları**

```dotenv
APP_URL=https://acmestore.test

DB_CONNECTION=mysql
DB_HOST=127.0.0.1
DB_PORT=3306
DB_DATABASE=acmestore
DB_USERNAME=root
DB_PASSWORD=
```

Kurulumdan sonra MySQL root şifresi boştur, Laravel'in varsayılanı da böyledir. Şifreyi MySQL sayfasından değiştirebilirsin.

## Günlük işler

### Bir sitede farklı PHP sürümü kullanmak

Sürümü **Servisler** sayfasından kur, sonra siteyi düzenleyip **PHP sürümü** alanından seç. Öteki siteler kendi sürümlerinde kalır.

### Terminalde PHP, Composer, Node.js ve MySQL kullanmak

**Ayarlar > Terminal entegrasyonu** bölümünde **PATH'e ekle**'ye bas. Yeni açılan terminal pencerelerinde `php`, `composer`, `node`, `npm`, `npx`, `mysql` ve `mysqldump` komutları çalışır. Bir projeye komut satırında kendi PHP sürümünü vermek için klasörüne `.php-version` dosyası koy:

```bash
echo "8.3" > .php-version
```

### Büyük bir SQL dosyasını içe aktarmak

Veritabanını **MySQL** sayfasında oluştur, sonra dosyayı terminalden aktar. En hızlı yol budur:

```bash
mysql -u root acmestore < yedek.sql
```

Root şifresi belirlediysen komuta `-p` ekle.

phpMyAdmin kullanacaksan **Nginx** sayfasındaki phpMyAdmin `client_max_body_size` değerini, **PHP** sayfasındaki `upload_max_filesize` ve `post_max_size` değerlerini yükselt.

### Alt alan adı kullanmak

Ayar gerekmez. `acmestore.test` eklendiğinde `admin.acmestore.test` ve öteki bütün alt alan adları aynı projeyi açar, sertifika onları da kapsar. Çok kiracılı (multi-tenant) Laravel uygulamaları için uygundur.

### `.test` dışında bir uzantı kullanmak

Uzantıyı **DNS** sayfasından ekle. `.localhost` ile biten adresler hiç ayar istemeden çalışır.

## Dosyalar nerede durur?

Her şey kök klasörün içindedir. Varsayılan yer `/Applications/StackPort` klasörüdür:

| Klasör | İçindekiler |
|---|---|
| `www/` | Burada tutmak istersen projelerin |
| `services/` | PHP, Nginx, MySQL, phpMyAdmin, Composer ve Node.js |
| `config/` | `php.ini`, `nginx.conf`, `my.cnf` ve site ayarları |
| `data/` | MySQL veritabanları |
| `logs/` | Servislerin log dosyaları |
| `ssl/` | Yerel sertifika otoritesi ve site sertifikaları |
| `backups/` | Her değişiklikten önce alınan ayar yedekleri |
| `bin/` | Terminalde kullanılan komutlar |

Varsayılan portlar 80 (HTTP), 443 (HTTPS), 3306 (MySQL) ve 35353'tür (DNS). Hepsi **Ayarlar**'dan değiştirilebilir.

## Güvenlik ve gizlilik

- **Hiçbir servis root olarak çalışmaz.** StackPort yardımcı daemon kurmaz, `sudoers` dosyasına dokunmaz. Yönetici şifresini yalnızca `/etc/resolver` içindeki dosyaları yazarken ya da silerken ister.
- **Sitelerin Mac'inde kalır.** MySQL ve DNS yalnızca `127.0.0.1` adresini dinler, Nginx başka cihazlardan gelen istekleri reddeder.
- **Hesap, analiz ve telemetri yoktur.** StackPort internete yalnızca [herkese açık sürüm listesini](https://github.com/AysimaPos/stackport-guncelleme) okumak ve kurduğun paketleri indirmek için bağlanır.
- **İndirmeler doğrulanır.** Paketler yayıncısından ya da herkese açık bir derleme servisinden gelir ve açılmadan önce SHA-256 toplamıyla karşılaştırılır.
- **Sertifika otoritesi sana aittir.** Mac'inde oluşturulur, özel anahtarı dışarı çıkmaz.

## Sorun giderme

### macOS uygulamayı açmıyor

[Kurulum](#kurulum) bölümündeki 4. adımı uygula. **Yine de Aç** düğmesi, uygulamayı bir kez açmayı denedikten sonra görünür.

### Tarayıcı `.test` adresimi bulamıyor

**DNS** sayfasındaki çözümleme testini çalıştır. Sunucu yanıt veriyor ama macOS adresi bulamıyorsa **Çözümleyicileri kur**'a bas. Test geçiyor da yalnızca tarayıcı açamıyorsa tarayıcının güvenli DNS (DNS over HTTPS) ayarını kapat, çünkü bu ayar yerel adresleri atlar.

### Tarayıcı bağlantının gizli olmadığını söylüyor

**SSL** sayfasında sertifika otoritesine güven ver. Firefox kendi sertifika deposunu kullanır: **Firefox'a tanıt**'a bas ve Firefox'u yeniden başlat.

### 80, 443 ya da 3306 portu dolu

Herd, Valet, MAMP ya da bir Homebrew servisi gibi başka bir araç çalışıyordur. **Doctor**, portu tutan programın adını gösterir. Onu durdur ya da **Ayarlar**'dan başka port seç.

### Nginx kurulmuyor

Xcode Command Line Tools kurulu olmalıdır. `xcode-select --install` komutunu çalıştırıp yeniden dene. Kurulum çıktısının tamamı **İşler** panelindedir.

## Sık sorulan sorular

### StackPort ücretsiz mi?

Evet. MIT lisanslı ve açık kaynaklıdır. Ücretli planı ve site sınırı yoktur.

### Intel Mac, Windows ya da Linux'ta çalışır mı?

Hayır. StackPort yalnızca Apple Silicon işlemcili Mac'ler için yazıldı.

### Homebrew ya da Docker gerekir mi?

Hayır. StackPort paketleri kendisi indirir ve sıradan macOS süreçleri olarak çalıştırır.

### Laravel dışındaki projelerde kullanabilir miyim?

Evet. `index.php` dosyası olan PHP projelerini ve düz statik klasörleri de çalıştırır.

### Mac'te XAMPP ya da MAMP yerine kullanabilir miyim?

Projelerine PHP ve MySQL yetiyorsa evet. Asıl fark web sunucusudur: StackPort Nginx kullanır, bu yüzden Apache'nin `.htaccess` dosyasındaki kurallar okunmaz. Laravel'in bu kurallara ihtiyacı yoktur.

### MariaDB, PostgreSQL, Redis ya da Xdebug desteği var mı?

Bunları servis olarak yönetmez. PHP paketlerinde Redis eklentisi bulunur, kendi çalıştırdığın bir Redis sunucusuna bağlanabilirsin. Xdebug yoktur.

### Laravel Herd, Valet, MAMP ve ServBay'den farkı ne?

Hepsi PHP sitelerini yerelde çalıştırır ve her biri başka bir ihtiyaca uyar. Aralık 2026 itibarıyla:

| | StackPort'tan farkı |
|---|---|
| **Laravel Herd** | Laravel'in resmi aracıdır, hata ayıklama özellikleri vardır. Yönetici yetkili bir arka plan servisi kullanır, yönetilen veritabanları ücretli Pro plandadır |
| **Laravel Valet** | Komut satırı aracıdır, Homebrew ister; veritabanı ayrıca kurulur |
| **MAMP** | macOS ve Windows'ta çalışır, Nginx'in yanında Apache de sunar |
| **ServBay** | Çok daha fazla dil ve veritabanı destekler, ücretsiz planı 5 siteyi kapsar |

Laravel, MySQL ve phpMyAdmin'i tek küçük uygulamada, tek klasörde ve root yetkisi olmadan kullanmak istiyorsan StackPort sana uyar.

### Ne kadar bellek kullanır?

Apple M1 işlemcide, bütün servisler açık ve boştayken uygulama ile penceresi bir işlemci çekirdeğinin yaklaşık %0,05'ini ve 190 MB bellek kullandı. MySQL buna yaklaşık 240 MB ekledi. İndirme dosyası, kuracağın paketler hariç 6 MB civarındadır.

### Canlı sunucuda kullanabilir miyim?

Hayır. StackPort geliştirme içindir. Boş veritabanı şifresi ve ekranda görünen PHP hataları gibi ayarlar kolaylık için seçilmiştir.

### StackPort'un kendisini nasıl güncellerim?

Yeni `.dmg` dosyasını indir ve Uygulamalar klasöründeki uygulamanın yerine koy. Sitelerin, veritabanların ve ayarların kök klasörde kalır.

## Kaldırma

**Ayarlar > Tehlikeli bölge > StackPort'u kaldır** yolunu izle. Servisler durdurulur; DNS dosyaları, sertifika, terminal entegrasyonu ve kök klasör silinir. Aksini seçmedikçe `www` klasörün kalır. Son olarak StackPort'u Çöp Sepeti'ne taşı.

## Kaynak koddan derleme

[Rust](https://rustup.rs) 1.95 ya da daha yenisi, güncel bir Node.js LTS sürümü, [pnpm](https://pnpm.io/installation) ve Xcode Command Line Tools gerekir.

```bash
git clone https://github.com/AysimaPos/StackPort.git
cd StackPort
pnpm install
pnpm tauri dev    # geliştirirken çalıştır
pnpm dmg          # uygulamayı ve kurulum dosyasını üret
```

Kurulum dosyası `src-tauri/target/release/bundle/dmg/` klasörüne yazılır. Kendi Mac'inde derlediğin uygulama macOS uyarısı olmadan açılır.

StackPort; [Tauri 2](https://tauri.app), Rust, React ve TypeScript ile yazıldı.

## Katkıda bulunma

Hata bildirimlerini ve önerilerini [Issues](https://github.com/AysimaPos/StackPort/issues) sayfasına yazabilirsin. macOS sürümünü ve **Doctor** çıktısını ekle, loglardaki özel bilgileri önce sil.

Pull request açmadan önce şunları çalıştır:

```bash
pnpm typecheck && pnpm lint && pnpm test
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
```

## Lisans

[MIT](LICENSE). PHP, Nginx, MySQL, phpMyAdmin, Composer ve Node.js kendi lisansları olan ayrı projelerdir, StackPort onları sen kurarken indirir. Laravel, sahibinin markasıdır; bu projenin Laravel ile bağlantısı yoktur.

StackPort, dükkânlar için [barkodlu satış programı](https://aysimapos.com) AysimaPOS'u geliştiren ekip tarafından hazırlandı.
