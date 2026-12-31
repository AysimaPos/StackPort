<div align="center">

<img src="docs/brand/app-icon-1024.png" width="112" alt="StackPort app icon">

# StackPort: local Laravel and PHP development environment for Mac

**English** | [Türkçe](README.tr.md)

[Download for macOS](https://github.com/AysimaPos/StackPort/releases/latest) | [Install](#install) | [Add a Laravel project](#run-a-laravel-project) | [Troubleshooting](#troubleshooting) | [FAQ](#frequently-asked-questions)

</div>

StackPort is a free, open-source Mac app that runs Laravel, PHP and static websites on your own computer. It installs and manages Nginx, PHP 8.2 to 8.5, MySQL and phpMyAdmin, and gives every project its own address with trusted HTTPS, such as `https://acmestore.test`. Everything lives in one folder, no service runs as root, and there is no limit on the number of sites.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/dashboard-dark-en.png">
  <img src="docs/screenshots/dashboard-light-en.png" alt="StackPort dashboard on macOS showing DNS, Nginx, PHP 8.3 and MySQL running for a local Laravel site">
</picture>

## What you get

| Component | Versions | What StackPort does with it |
|---|---|---|
| **PHP-FPM** | 8.2, 8.3, 8.4, 8.5 | Runs several versions side by side; each site picks its own |
| **Nginx** | current stable | Serves your sites over HTTP and HTTPS on the standard ports |
| **MySQL** | 8.4 LTS | Creates and drops databases, changes or resets the root password |
| **phpMyAdmin** | 5.2 | Opens with one click, with its own upload limit |
| **Composer** | 2 | Ready in the terminal, uses the PHP version of the project |
| **Node.js** | 24 LTS, 26 LTS | `node`, `npm` and `npx` for Vite and front-end builds |
| **Built-in DNS** | | Answers `.test` names on your Mac, with no edits to `/etc/hosts` |
| **Local certificate authority** | | Issues and renews an HTTPS certificate for every site |

You also get:

- **A menu bar app.** Start, stop and restart services, open your sites or phpMyAdmin without opening the window.
- **Settings in the interface.** Edit `php.ini`, the PHP-FPM pool, `nginx.conf` and `my.cnf` with forms or as text. Each file is checked and backed up before the change is applied.
- **A Laravel doctor.** It checks `.env`, `APP_KEY`, `vendor`, folder permissions, the PHP version and the database, and can fix many problems with one click.
- **A system doctor.** It finds port conflicts, DNS and certificate problems, leftover processes and low disk space.
- **Live logs** for Nginx, PHP-FPM, MySQL and `laravel.log` in one place.
- **Updates you control.** StackPort tells you when a new PHP, Nginx or MySQL version is out. Nothing is installed until you press Update, and the version you were using is kept so you can go back.
- **English and Turkish**, light and dark theme. The first start follows the language of your Mac.

<img src="docs/screenshots/packages-en.png" alt="StackPort packages page with PHP 8.2 to 8.5, Nginx, MySQL, phpMyAdmin, Composer and Node.js versions">

## Requirements

- A Mac with Apple Silicon (M1 or later). Intel Macs are not supported.
- macOS 14 Sonoma or later.
- Xcode Command Line Tools, because Nginx is compiled on your Mac during installation. Install them with `xcode-select --install`.
- An internet connection to download the packages.

## Install

1. Download the `.dmg` file from the [latest release](https://github.com/AysimaPos/StackPort/releases/latest).
2. Open it and drag **StackPort** into **Applications**.
3. Open StackPort. The first time, macOS stops it because the app is not notarized by Apple.
4. Go to **System Settings > Privacy & Security**, scroll down and click **Open Anyway**, then confirm. macOS remembers the choice. Apple describes the same steps in [Open a Mac app from an unknown developer](https://support.apple.com/en-us/102445).

If you would rather not run a downloaded app, you can [build it from source](#build-from-source).

### The first start

A short wizard prepares everything:

1. **Root folder.** Where services, databases and projects are kept. The default is `/Applications/StackPort`.
2. **System preparation.** One small file lets macOS find `.test` names. This is the only step that needs an administrator password. The local certificate authority is added to your login keychain, and to Firefox if you use it. You can skip both and do them later.
3. **Services.** Choose the packages and versions to install. Nginx takes a few minutes because it is compiled for your Mac.
4. **Startup.** Decide whether StackPort opens at login and which services start with it.

## Run a Laravel project

**An existing project**

1. Open **Sites** and click **Add site**.
2. Choose the project folder. It can be inside `/Applications/StackPort/www` or anywhere else on your Mac.
3. StackPort recognises Laravel, sets `public` as the web root and suggests a domain. Pick the PHP version and save.
4. Click **Open in browser**.

If something is missing, the site's **Doctor** shows it. The `.env` helper can fill in `APP_URL` and the database settings for you; it shows every line before changing it and keeps a backup.

**A new project**

Turn on the terminal integration in **Settings** first, then open a new terminal window:

```bash
cd /Applications/StackPort/www
composer create-project laravel/laravel acmestore
```

Then add the `acmestore` folder on the Sites page.

**Database settings for `.env`**

```dotenv
APP_URL=https://acmestore.test

DB_CONNECTION=mysql
DB_HOST=127.0.0.1
DB_PORT=3306
DB_DATABASE=acmestore
DB_USERNAME=root
DB_PASSWORD=
```

The MySQL root password is empty after installation, which is Laravel's own default. You can change it on the MySQL page.

## Everyday tasks

### Use a different PHP version for one site

Install the version on the **Services** page, then edit the site and choose it under **PHP version**. The other sites keep theirs.

### Use PHP, Composer, Node.js and MySQL in the terminal

Go to **Settings > Terminal integration** and click **Add to PATH**. New terminal windows then have `php`, `composer`, `node`, `npm`, `npx`, `mysql` and `mysqldump`. To give a project its own PHP version on the command line, put a `.php-version` file in its folder:

```bash
echo "8.3" > .php-version
```

### Import a large SQL file

Create the database on the **MySQL** page, then import the file in the terminal, which is the fastest way:

```bash
mysql -u root acmestore < backup.sql
```

Add `-p` if you have set a root password.

To use phpMyAdmin instead, raise its `client_max_body_size` on the **Nginx** page and `upload_max_filesize` and `post_max_size` on the **PHP** page.

### Use subdomains

There is nothing to set up. Once `acmestore.test` is added, `admin.acmestore.test` and every other subdomain open the same project, and the certificate covers them too. This suits multi-tenant Laravel apps.

### Use a domain suffix other than `.test`

Add it on the **DNS** page. Names ending in `.localhost` work without any setup.

## Where things are kept

Everything is inside the root folder, `/Applications/StackPort` by default:

| Folder | Contents |
|---|---|
| `www/` | Your projects, if you want to keep them here |
| `services/` | PHP, Nginx, MySQL, phpMyAdmin, Composer and Node.js |
| `config/` | `php.ini`, `nginx.conf`, `my.cnf` and site settings |
| `data/` | MySQL databases |
| `logs/` | Log files of the services |
| `ssl/` | The local certificate authority and site certificates |
| `backups/` | Copies of settings files made before each change |
| `bin/` | The commands used in the terminal |

Default ports are 80 (HTTP), 443 (HTTPS), 3306 (MySQL) and 35353 (DNS). You can change them in **Settings**.

## Security and privacy

- **No service runs as root.** StackPort installs no helper daemon and changes nothing in `sudoers`. It asks for an administrator password only to write or remove the files in `/etc/resolver`.
- **Your sites stay on your Mac.** MySQL and DNS listen on `127.0.0.1`, and Nginx refuses requests that come from other devices.
- **No accounts, analytics or telemetry.** StackPort connects to the internet only to read its [public version list](https://github.com/AysimaPos/stackport-guncelleme) and to download the packages you install.
- **Verified downloads.** Each package comes from its publisher or a public build service and is checked against a SHA-256 checksum before it is opened.
- **Your own certificate authority.** It is created on your Mac and its private key never leaves it.

## Troubleshooting

### macOS says the app cannot be opened

Follow step 4 of [Install](#install). The **Open Anyway** button appears only after you have tried to open the app once.

### The browser cannot find my `.test` address

Open the **DNS** page and run the resolution test. If the server answers but macOS does not find the name, click **Install resolvers**. If the test passes and only the browser fails, turn off its secure DNS setting (DNS over HTTPS), which skips local names.

### The browser says the connection is not private

Open the **SSL** page and trust the certificate authority. Firefox has its own certificate store: click **Add to Firefox** and restart it.

### Port 80, 443 or 3306 is already in use

Another tool is running, for example Herd, Valet, MAMP or a Homebrew service. **Doctor** names the program that holds the port. Stop it, or choose other ports in **Settings**.

### Nginx does not install

Check that the Xcode Command Line Tools are installed: run `xcode-select --install`, then try again. The full output is in the **Jobs** panel.

## Frequently asked questions

### Is StackPort free?

Yes. It is open source under the MIT license, with no paid plan and no site limit.

### Does it work on Intel Macs, Windows or Linux?

No. StackPort is built for Apple Silicon Macs only.

### Do I need Homebrew or Docker?

No. StackPort downloads the packages itself and runs them as normal macOS processes.

### Can I use it for projects that are not Laravel?

Yes. It serves any PHP project with an `index.php` file and plain static folders.

### Can I use StackPort instead of XAMPP or MAMP on a Mac?

Yes, if your projects need PHP and MySQL. The main difference is the web server: StackPort uses Nginx, so rules in Apache `.htaccess` files are not read. Laravel does not need them.

### Does it support MariaDB, PostgreSQL, Redis or Xdebug?

Not as managed services. The bundled PHP builds include the Redis extension, so you can connect to a Redis server you run yourself. Xdebug is not included.

### How is StackPort different from Laravel Herd, Valet, MAMP and ServBay?

All of them run PHP sites locally, and each suits a different need. As of December 2026:

| | How it differs from StackPort |
|---|---|
| **Laravel Herd** | Official Laravel tool with debugging features. It uses a background service with administrator rights, and managed databases are part of the paid Pro plan |
| **Laravel Valet** | Command-line tool that needs Homebrew; the database is installed separately |
| **MAMP** | Runs on macOS and Windows, offers Apache as well as Nginx |
| **ServBay** | Supports many more languages and databases; the free plan covers 5 websites |

StackPort is a good fit if you want Laravel, MySQL and phpMyAdmin in one small app that keeps everything in a single folder and does not run anything as root.

### How much memory does it use?

On an Apple M1 with every service running and nothing to do, the app and its window used about 0.05% of one CPU core and 190 MB of memory. MySQL used about 240 MB more. The download is about 6 MB, before the packages you choose to install.

### Is it safe to use on a live server?

No. StackPort is for development. The settings favour convenience, such as an empty database password and visible PHP errors.

### How do I update StackPort itself?

Download the new `.dmg` and replace the app in Applications. Your sites, databases and settings stay in the root folder.

## Uninstall

Go to **Settings > Danger zone > Uninstall StackPort**. It stops the services and removes the DNS files, the certificate, the terminal integration and the root folder. Your `www` folder is kept unless you choose otherwise. Then move StackPort to the Trash.

## Build from source

You need [Rust](https://rustup.rs) 1.95 or later, a current Node.js LTS, [pnpm](https://pnpm.io/installation) and the Xcode Command Line Tools.

```bash
git clone https://github.com/AysimaPos/StackPort.git
cd StackPort
pnpm install
pnpm tauri dev    # run it while developing
pnpm dmg          # build the app and the installer
```

The installer is written to `src-tauri/target/release/bundle/dmg/`. An app built on your own Mac opens without the macOS warning.

StackPort is written with [Tauri 2](https://tauri.app), Rust, React and TypeScript.

## Contributing

Bug reports and suggestions are welcome in [Issues](https://github.com/AysimaPos/StackPort/issues). Please include your macOS version and the output of **Doctor**, and remove anything private from logs first.

Before opening a pull request, run:

```bash
pnpm typecheck && pnpm lint && pnpm test
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
```

## License

[MIT](LICENSE). PHP, Nginx, MySQL, phpMyAdmin, Composer and Node.js are separate projects with their own licenses; StackPort downloads them when you install them. Laravel is a trademark of its owner, and this project is not affiliated with it.

StackPort is developed by the team behind [AysimaPOS](https://aysimapos.com), a cloud point of sale and inventory app for shops.
