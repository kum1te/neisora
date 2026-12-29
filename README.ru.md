<div align="center">
  <img src="docs/assets/v2/banner.svg" width="100%" alt="neisora. 2.0" />
  <p><strong>Your YouTube Music, but better.</strong></p>
  <p><a href="#установка">Как установить</a>　·　<a href="#галерея">Галерея</a>　·　<a href="#клавиши">Клавиши</a>　·　<a href="README.md">English</a></p>
</div>

[![Сейчас играет. TV Girl — Not Allowed, текст песни и визуализатор](docs/assets/v2/play-ru.png)](docs/assets/v2/play-ru.png)

Включи любимый микс из YouTube Music, поставь следующим трек с диска и разверни плеер. Фон движется в такт музыке. Хочешь ещё раз услышать припев? Нажми на его первую строку в синхронизированном тексте. Если слова не совпадают с записью, выбери другую версию текста или сдвинь его по времени.

**neisora** — независимый плеер для Linux, Windows и macOS. В версии 2.0 мы переписали интерфейс на Qt Quick. За работу плеера отвечает Rust, за звук — mpv. Вкладку YouTube Music можно закрыть.

## Установка

**[Скачать neisora 2.0.3](https://github.com/kum1te/neisora/releases/tag/v2.0.3)**

В разделе **Assets** выбери один файл для своей системы. Для Linux проще всего начать с AppImage, для Windows — с установщика.

| Система | Какой файл выбрать | Как запустить |
| --- | --- | --- |
| **Linux** · x64 | AppImage | Разреши запуск файла в его свойствах и открой двойным щелчком. |
| | Portable · `.tar.gz` | Распакуй архив и запусти `./neisora` из папки плеера. |
| **Windows 10/11** · x64 | Установщик · `-setup.exe` | Пройди установку и открой neisora через меню «Пуск». |
| | Portable · `.zip` | Распакуй **весь** архив и запусти `neisora.exe`. |
| **macOS 15+** · Apple Silicon | Образ · `.dmg` | Перетащи neisora в «Программы» и открой оттуда. |

<details>
<summary><strong>Системные требования и проверка файлов</strong></summary>

- **Linux** требует glibc 2.35 или новее, ALSA и libpulse. Если нет FUSE, запусти AppImage из его папки командой `APPIMAGE_EXTRACT_AND_RUN=1 ./имя-файла.AppImage`. Для входа используется WebKitGTK 4.1 или встроенный вариант, которому нужны пользовательские пространства имён и OverlayFS.
- **Windows** использует Microsoft Edge WebView2 для входа. У приложения нет цифровой подписи издателя, поэтому Windows может показать предупреждение.
- **macOS** требует Mac с чипом Apple Silicon. Приложение не прошло нотарификацию Apple, поэтому macOS может заблокировать первый запуск.

Скачивай файлы со страницы релиза. Перед запуском сравни контрольную сумму SHA-256 своего файла со значением в `SHA256SUMS`.

</details>

## Галерея

<a href="docs/assets/v2/home-ru.png"><img src="docs/assets/v2/home-ru.png" width="49%" alt="Главная и подборки" /></a>
<a href="docs/assets/v2/queue-ru.png"><img src="docs/assets/v2/queue-ru.png" width="49%" alt="Очередь и поиск по трекам" /></a>

**Собери очередь на вечер.** Начни с поиска без входа или подключи аккаунт для личных миксов, плейлистов и отметок «Нравится». Перетаскивай треки в очереди, отменяй случайные изменения и добавляй музыку из своих папок. После перезапуска плеер откроется на паузе там, где ты остановился.

<a href="docs/assets/v2/eq-ru.png"><img src="docs/assets/v2/eq-ru.png" width="49%" alt="Восемь полос эквалайзера и сравнение A/B" /></a>
<a href="docs/assets/v2/stats-ru.png"><img src="docs/assets/v2/stats-ru.png" width="49%" alt="Статистика прослушиваний за неделю" /></a>

**Настрой звук под наушники и колонки.** Сравни две настройки эквалайзера кнопками A/B. Для тонкой настройки есть восемь параметрических полос, предусиление и лимитер. Привяжи профиль к аудиоустройству, и плеер вспомнит его при подключении.

**Посмотри, что слушал чаще всего.** Включи локальную статистику и посмотри сводку за сегодня, неделю, месяц или год. Узнай, сколько времени ты провёл с музыкой, какие треки включал чаще и кто из исполнителей попал в топ. Статистика хранится на этом компьютере.

<sub>В плеере — <a href="https://music.youtube.com/watch?v=r0xTqwKMOyk">TV Girl — Not Allowed</a>. Для снимков мы выбрали треки вручную. Статистика приведена для примера. Нажми на снимок, чтобы увеличить его.</sub>

<details>
<summary><strong>Тексты песен, ссылки и статус в Discord</strong></summary>

- **Тексты.** В «Сейчас играет» можно просмотреть несколько версий и сохранить подходящую для трека. Подсветка отдельных слов доступна, когда источник передаёт время каждого слова.
- **Ссылки.** Нажми «Поделиться» рядом с сердечком и выбери, где другу удобнее открыть трек — в YouTube Music или на YouTube.
- **Discord.** На Linux включи Discord Rich Presence в настройках. Публикация названий локальных файлов включается отдельно. При паузе статус исчезает.

</details>

## Клавиши

| Поиск | Пауза и воспроизведение | На 5 секунд назад или вперёд | Звук | Повтор |
| :---: | :---: | :---: | :---: | :---: |
| <kbd>Ctrl</kbd> + <kbd>K</kbd> | <kbd>Пробел</kbd> | <kbd>←</kbd>　<kbd>→</kbd> | <kbd>M</kbd> | <kbd>R</kbd> |

На macOS для поиска также работает <kbd>⌘</kbd> + <kbd>K</kbd>.

<details>
<summary><strong>Как собрать плеер из исходников</strong></summary>

Для сборки нужны Rust, CMake, компилятор C++17, Qt 6.10+ и libmpv. Сначала установи [зависимости для своей системы](https://github.com/kum1te/neisora/blob/v2.0.3/src-tauri/crates/qt-shell/README.md).

```sh
git clone --branch v2.0.3 https://github.com/kum1te/neisora.git
cd neisora
cargo build --locked --manifest-path src-tauri/Cargo.toml -p neisora-qt -p neisora-login
```

[Сборка и проверки в CI](https://github.com/kum1te/neisora/blob/v2.0.3/.github/workflows/qt-dev.yml) · [Руководство для разработчиков](https://github.com/kum1te/neisora/blob/v2.0.3/docs/AI-DEVELOPMENT.md)

</details>

---

[Сообщить об ошибке](https://github.com/kum1te/neisora/issues/new/choose) · [Предложить функцию](https://github.com/kum1te/neisora/discussions/new?category=ideas) · [Безопасность](https://github.com/kum1te/neisora/blob/v2.0.3/docs/SECURITY.md) · [GPL-3.0-only](https://github.com/kum1te/neisora/blob/v2.0.3/LICENSE)

Спасибо [@rylaix](https://github.com/rylaix) за сокращение записи на диск и расхода памяти в [2.0.2](https://github.com/kum1te/neisora/pull/1).

<sub>neisora не связана с Google или YouTube. Проект использует неофициальные интерфейсы YouTube Music, поэтому изменения сервиса могут повлиять на работу плеера.</sub>
