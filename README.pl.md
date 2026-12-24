# Fortuna

[English](README.md)

Wersja warstwy zgodności Xbox Series dla Windowsa, dostrojona pod karty AMD Radeon, z własnym launcherem.

![Launcher](docs/launcher-pl.png)

> **Nie ma tu plików gry.** W repozytorium nie ma plików, kodu ani zasobów gry, save'ów ani cache'u shaderów, a Fortuna nigdy nie pobiera gry. Potrzebujesz własnej kopii wersji na Xbox Series. Projekt nie jest związany z twórcą ani wydawcą gry.

## Co w niej jest

- **Karty bez mesh shaderów.** Radeony RX 5000 (RDNA1) i podobne działają przez emulację na compute, opartą na NoMesh.
- **Kolory bez ray tracingu.** Karty, które nie liczą promieni, dostają zastępcze światło odbite, odbicia i balans bieli, porównane obok siebie z obrazem z ray tracingiem.
- **Anti-Lag na każdej karcie.** Anti-Lag 2 od AMD tam, gdzie ma go sterownik, a gdzie indziej własne rozwiązanie. Działa też z generowaniem klatek.
- **Benchmark.** Gra sama przelatuje przez 10 miejsc i wypisuje FPS w każdym, razem z ustawieniami. Działa na kopii save'ów.
- **Launcher w jednym pliku.** Ustawienia z gotowymi zestawami, klawiatura i mysz, save'y, mody, przygotowanie shaderów i brakujące składniki. Po polsku i angielsku.
- **Panel w grze.** F9 pokazuje wykresy na żywo, F10 ustawienia.
- **Autozapis przed i po misji.** Domyślnie wyłączony.

## Pomiary

Radeon RX 7800 XT, Ryzen 9 9950X, 1920x1200, tryb Series X, FSR w natywnej rozdzielczości, bez generowania klatek. Jeden przelot wbudowanego benchmarka, wersja max31.

| Miejsce | FPS | Najgorszy 1% |
| --- | ---: | ---: |
| Roboty drogowe na północy | 49,1 | 40,9 |
| Plaża Vice Beach | 48,4 | 39,3 |
| Leaf Links, pole golfowe | 47,7 | 35,4 |
| Droga za miastem | 46,6 | 35,6 |
| Bagna Grassrivers | 44,6 | 35,5 |
| Hotele przy plaży, wieczór | 44,3 | 32,0 |
| Centrum, dzień | 40,4 | 26,8 |
| Aleja na północ od centrum | 39,2 | 27,0 |
| Wyspy Key Lento | 39,0 | 21,4 |
| Centrum nocą | 38,3 | 27,2 |

Ścieżka dla RX 5000 jest testowana głównie na RX 7800 XT z wyłączonymi mesh shaderami i ray tracingiem. Gra działała też na prawdziwym RX 5700 XT, ale starsza wersja raz straciła tam kartę (`0x887A0006`). Przyczyna nie jest jeszcze znana, więc raporty z prawdziwych kart są mile widziane.

## Jak używać

1. Wrzuć `fortuna.exe` do osobnego folderu i uruchom.
2. Otwórz **Składniki**. Zobaczysz, co jest, a czego brakuje, i doinstalujesz braki.
3. Wskaż własną kopię gry i kliknij **Graj**.

Pierwsze uruchomienie trwa dłużej, bo kompilują się shadery. Możesz to zrobić wcześniej w **Wydajność > Shadery**.

Potrzebny jest Windows 10 lub 11 (64-bit), procesor z AVX2 i karta z Direct3D 12. Przy 8 GB pamięci karty zacznij od trybu Series S. Gra rezerwuje około 24 GB pamięci, więc plik stronicowania Windowsa powinien mieć co najmniej 12 GB. Launcher to sprawdza i może go ustawić.

## Co gdzie leży

| Folder | Co to jest |
| --- | --- |
| `engine/` | Warstwa zgodności (`vodka.exe`), Rust i HLSL |
| `launcher/` | Launcher (`fortuna.exe`), Rust i egui |

Budowanie opisuje [BUILDING.md](BUILDING.md) (po angielsku).

## Prywatność

Launcher niczego nie wysyła bez Twojej zgody. Za zgodą wysyła czas gry, FPS, ustawienia, podzespoły komputera, a po crashu także log. Wersja zbudowana z tego źródła nie ma adresu serwera, więc nie wyśle nic, dopóki sam go nie wpiszesz.

## Zgłaszanie błędów

Podaj kartę, wersję sterownika, wersję z lewego dolnego rogu launchera i najnowszy plik z folderu `logs`. Nie dołączaj plików gry, cache'u shaderów ani save'ów.

## Podziękowania

Fortuna opiera się na pracy innych osób. Pełna lista jest w [CREDITS.md](CREDITS.md).

## Licencja

GPL-3.0-or-later, zobacz [LICENSE](LICENSE). Części na innych licencjach mają obok własne informacje.
