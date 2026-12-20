# <img src="assets/icon.png" width="40" alt=""> pixelift

[![CI](https://github.com/EduardoMontarez/pixelift/actions/workflows/ci.yml/badge.svg)](https://github.com/EduardoMontarez/pixelift/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

[English](README.md) · **Türkçe**

**Görselleri ve animasyonlu GIF'leri büyüten ve kalitesini arttıran** hızlı bir masaüstü uygulaması
ve komut satırı aracı (aynı zamanda bir Rust kütüphanesi). Yapay zekâ modeli indirmez, GPU ya da
Python gerektirmez: yalnızca iki küçük programdan oluşur.

![pixelift masaüstü uygulaması](docs/app_tr.png)

- **Fotoğraf ve çizimler**: halkalanma (ringing) bastırmalı Lanczos / bikübik büyütme, kenarları
  koruyan gürültü azaltma, JPEG blok izi giderme ve hale bırakmayan keskinleştirme.
- **Piksel art**: otomatik algılanır ve Scale2x / Scale3x ile büyütülür. Kenarlar keskin kalır ve
  yeni renk eklenmez. Daha önce en yakın komşu yöntemiyle büyütülmüş piksel art önce kendi doğal
  çözünürlüğüne indirilir.
- **Animasyonlu GIF**: her kare işlenir. Kare süreleri, döngü ve saydamlık korunur; kare atma
  (disposal) yöntemleri doğru uygulanır.
- **Toplu işlem**: klasör verebilirsiniz (istenirse alt klasörlerle birlikte), klasör yapısı korunur.
- **Hızlı**: çok çekirdekli çalışır. 20 iş parçacıklı bir masaüstü işlemcide 2400×1500 → 4800×3000
  büyütme yarım saniyenin altında sürer.

## Hızlı başlangıç

**Windows**

1. [Son sürüm](https://github.com/EduardoMontarez/pixelift/releases/latest) sayfasını açın ve adı
   `windows-msvc.zip` ile biten dosyayı indirin.
2. Zip dosyasına sağ tıklayıp **Tümünü ayıkla**'yı seçin ve çıkan klasörü açın.
3. `pixelift-gui.exe` dosyasına çift tıklayın. Windows "Windows bilgisayarınızı korudu" derse
   **Ek bilgi**'ye, ardından **Yine de çalıştır**'a tıklayın
   ([bu uyarı neden çıkıyor](#windows-uyarısı-hakkında)).
4. Görselleri, GIF'leri ya da bir klasörü pencereye sürükleyin veya dosya seçmek için boş alana
   tıklayın.
5. Boyutu seçin (varsayılan 2×) ve **İyileştir** düğmesine basın.
6. Dosyada **Bitti** yazınca **Karşılaştır**'a basın ve kaydırıcıyı sürükleyerek orijinali ve
   sonucu yan yana görün. **Klasörde göster** yeni dosyayı seçili hâlde klasöründe açar.

Sonuçlar orijinallerin yanına `ad_pixelift.png` (ya da `.jpg`, `.gif` vb.) olarak kaydedilir.
Orijinal dosyalara asla dokunulmaz.

**macOS ve Linux**

Aynı sayfadan sisteminize uygun `.tar.gz` dosyasını indirin (Apple işlemcili Mac için
`aarch64-apple-darwin`, Intel Mac için `x86_64-apple-darwin`, Linux için `x86_64-unknown-linux-gnu`),
açın ve uygulamayı terminalden başlatın:

```sh
tar xzf pixelift-*.tar.gz
cd pixelift-*/
./pixelift-gui
```

macOS "geliştirici doğrulanamadı" diyerek açmazsa, o klasörde bir kez
`xattr -d com.apple.quarantine pixelift-gui pixelift` komutunu çalıştırın.

## Önce ve sonra

320×200 boyutunda bir JPEG (kalite 45), 4 kat büyütülmüş hâli. Kırpımlar %100 boyutta gösteriliyor.

| En yakın komşu | Bilinear | **pixelift** |
|:---:|:---:|:---:|
| ![](docs/sun_nearest.png) | ![](docs/sun_bilinear.png) | ![](docs/sun_pixelift.png) |
| ![](docs/fence_nearest.png) | ![](docs/fence_bilinear.png) | ![](docs/fence_pixelift.png) |

32×32 piksel art GIF, 6 kat büyütülmüş hâli (pixelift bunun piksel art olduğunu kendisi algıladı):

| Orijinal | En yakın komşu | **pixelift** |
|:---:|:---:|:---:|
| ![](docs/ball.gif) | ![](docs/ball_nearest.gif) | ![](docs/ball_pixelift.gif) |

Bütün örnekler `cargo run --release --example samples` komutuyla, kod tarafından çizilerek üretilir.

## Masaüstü uygulaması ayarları

| Ayar | Ne işe yarar |
|---|---|
| **Boyut** | Sonucun kaç kat büyük olacağı. 1× boyutu korur, yalnızca görseli temizler. **Özel** 1× ile 8× arasında istediğiniz değeri alır. |
| **İçerik** | **Otomatik** piksel art'ı tanır, geri kalan her şeyi fotoğraf olarak işler. **Çizim / anime** çizimlerde ve ekran görüntülerinde çizgileri temizler. **Piksel art** sprite'ları ve retro grafikleri keskin tutar, yeni renk eklemez. |
| **Keskinlik** | Kenarların ne kadar keskinleştirileceği. 0 kapatır. |
| **Gürültü azaltma** | Grenleri ve sıkıştırma gürültüsünü yumuşatır. Yüksek değerler daha temiz ama daha yumuşak görünür. |
| **Otomatik kontrast** | Soluk görselin parlaklık aralığını genişletir. |
| **Biçim** | Orijinal biçimi korur ya da PNG, JPG, WebP veya GIF olarak kaydeder. |
| **Kaydetme yeri** | Orijinalin yanına ya da seçtiğiniz bir klasöre. |
| **Var olan dosyaların üzerine yaz** | Aynı adlı eski sonuçların yerine yenisini yazar. Kapatırsanız o dosyalar atlanır. |
| **Gelişmiş** | Örnekleme filtresi, hale bastırma, JPEG blok temizleme, GIF renk kalitesi ve JPEG kalitesi. Varsayılanlar çoğu görsele uyar; **Varsayılanlara dön** hepsini geri alır. |

Uygulama Türkçe ve İngilizcedir. Sistem dilini izler; başlık çubuğundaki **EN / TR** dili
değiştirir, `PIXELIFT_LANG=tr` veya `PIXELIFT_LANG=en` ortam değişkeni de açılıştaki dili belirler.

Her sürüm arşivinde iki program vardır: masaüstü uygulaması `pixelift-gui` ve
[aşağıda](#komut-satırı) anlatılan komut satırı aracı `pixelift`.

### Windows uyarısı hakkında

Programlar dijital olarak imzalı değildir, çünkü imza sertifikası ücretlidir. Windows SmartScreen,
imzasız yeni programlar ilk kez açıldığında uyarı gösterir. Sürüm dosyaları bu kaynak koddan GitHub
Actions tarafından derlenir ve her derleme [Actions](https://github.com/EduardoMontarez/pixelift/actions)
sayfasında görünür. İsterseniz aşağıdaki gibi kendiniz de derleyebilirsiniz.

## Diğer kurulum yolları

**Cargo ile** (Rust 1.88 veya üstü):

```sh
cargo install --git https://github.com/EduardoMontarez/pixelift pixelift       # komut satırı aracı
cargo install --git https://github.com/EduardoMontarez/pixelift pixelift-gui   # masaüstü uygulaması
```

**Kaynaktan derleme**:

```sh
git clone https://github.com/EduardoMontarez/pixelift
cd pixelift
cargo build --release --workspace   # target/release/pixelift ve target/release/pixelift-gui
```

Linux'ta masaüstü uygulamasını derlemek için X11/Wayland geliştirme paketleri gerekir, örneğin
`sudo apt install libxkbcommon-dev libgl1-mesa-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev`.

## Komut satırı

```sh
pixelift foto.jpg                         # 2 kat büyütür, foto_pixelift.jpg dosyasını yazar
pixelift foto.jpg -s 4 -o buyuk.png       # 4 kat büyütür, PNG olarak kaydeder
pixelift sprite.gif -s 6                  # piksel art GIF, otomatik algılanır
pixelift anime.png -m art -s 2            # çizimler için: daha güçlü temizlik, daha net çizgiler
pixelift gurultulu.jpg -s 1 --denoise 0.6 # boyutu değiştirmeden temizler
pixelift taramalar/ -r -o cikti/ -W 3000  # klasördeki ve alt klasörlerdeki her görsel, 3000 px genişlik
pixelift eski.jpg --auto-levels -f webp   # soluk kontrastı düzeltir, WebP'ye çevirir
```

`-o` vermezseniz çıktı, girdinin yanına dosya adına `_pixelift` eklenerek yazılır. Hedefte aynı adlı
bir dosya varsa `-y` vermediğiniz sürece atlanır.

Windows'ta `pixelift.exe` dosyasına çift tıklarsanız, aynı klasörde `pixelift-gui.exe` varsa masaüstü
uygulaması açılır. Yoksa görselleri bir konsol penceresinde ister. Görselleri doğrudan
`pixelift.exe` dosyasının üzerine de bırakabilirsiniz.

### Seçenekler

| Seçenek | Açıklama |
|---|---|
| `-s, --scale <KAT>` | Büyütme oranı, ör. `2`, `4`, `1.5`. Boyutu değiştirmeden iyileştirmek için `1`. Varsayılan `2`. |
| `-W, --width <PX>` / `-H, --height <PX>` | En-boy oranını koruyarak hedef boyut. İkisi birden verilirse görsel bu kutuya sığdırılır. |
| `--stretch` | `-W` ve `-H` ile birlikte, görsel bozulsa bile tam olarak o boyutu kullanır. |
| `-m, --mode <MOD>` | `auto` (varsayılan), `photo`, `art` veya `pixel`. |
| `--filter <FİLTRE>` | `lanczos3` (varsayılan), `catmull-rom`, `mitchell`, `bilinear`. |
| `--sharpen <0-3>` | Keskinleştirme miktarı. Varsayılanlar: photo 0.5, art 0.8, pixel 0. |
| `--denoise <0-1>` | Gürültü ve sıkıştırma izi temizliği. Varsayılanlar: photo 0.15, art 0.45, pixel 0. |
| `--deblock <0-1>` | JPEG blok izi giderme. JPEG girdilerde varsayılan 0.5. |
| `--antiring <0-1>` | Büyütürken hale bastırma. Varsayılanlar: photo 0.5, art 0.85. |
| `--auto-levels` | Kontrastı otomatik olarak açar. |
| `-f, --format <BİÇİM>` | `png`, `jpg`, `webp`, `gif`, `bmp`, `tiff`, `qoi`, `tga`. Varsayılan olarak girdinin biçimi korunur. |
| `-o, --output <YOL>` | Çıktı dosyası (tek girdi için) veya klasör. |
| `-r, --recursive` | Alt klasörleri de işler. |
| `-y, --overwrite` | Var olan dosyaların üzerine yazar. |
| `--jpeg-quality <1-100>` | Varsayılan 92. |
| `--gif-quality <1-100>` | GIF renk indirgeme kalitesi. Varsayılan 80. Yükseldikçe yavaşlar. |
| `--suffix <METİN>` | Girdinin yanına yazarken dosya adına eklenen ek. Varsayılan `_pixelift`. |
| `-j, --jobs <N>` | İş parçacığı sayısı. Varsayılan olarak bütün çekirdekler kullanılır. |
| `-q, --quiet` | Yalnızca hataları yazdırır. |

Desteklenen girdi biçimleri: PNG, JPEG, WebP, GIF, BMP, TIFF, QOI, TGA, ICO, PNM.

## Nasıl çalışır?

**Photo / art modu**, sırasıyla:

1. **Blok izi giderme** (JPEG girdiler): her 8×8 blok sınırında, iki taraf da düzse ve aralarında
   küçük bir basamak varsa bu basamak yumuşak bir geçişe yayılır. Gerçek kenarlara dokunulmaz.
2. **Gürültü azaltma**: YCbCr uzayında [guided filter](https://kaiminghe.github.io/eccv10/).
   Parlaklık hafifçe yumuşatılır. Renk ise parlaklık rehber alınarak daha güçlü yumuşatılır; böylece
   renk gürültüsü ve JPEG renk lekeleri kaybolur ama kenarlar keskin kalır. Bu adım, izler büyümeden
   önce kaynak çözünürlükte çalışır.
3. **Yeniden örnekleme**: önceden çarpılmış (premultiplied) alfa üzerinde ayrılabilir Lanczos3 veya
   bikübik filtre; saydam pikseller görünen kenarlara karışmaz. *Anti-ringing*, çekirdeğin negatif
   loblarının taşmasını en yakın kaynak piksellere göre sınırlar; Lanczos'un bilinen halelerini yok
   eder.
4. **Keskinleştirme**: yalnızca parlaklık üzerinde unsharp mask uygulanır, bu yüzden renk saçaklanması
   olmaz. Yumuşak bir eşik gürültüyü yok sayar; taşma sınırlayıcı da her pikseli yerel en küçük /
   en büyük değerine yakın tutar. Kenarlar netleşir ama parlak ya da koyu hale oluşmaz.

**Pixel modu**: pixelift önce görselin tekdüze N×N bloklardan oluşup oluşmadığına bakar (en yakın
komşu ile önceden büyütülmüş görseller) ve öyleyse görseli doğal çözünürlüğüne indirir. Ardından
Scale2x / Scale3x adımlarını uygular (2×, 3×, 4×, 6×, 8×, 9×, …) ve kalan kesirli kısmı en yakın
komşu ile tamamlar. Çıktıdaki her renk orijinal paletten gelir.

**Auto modu**, görselde en fazla 256 renk varsa, kenarlar çoğunlukla sertse, neredeyse hiç yumuşak
geçiş yoksa ve doğal boyutu küçükse ya da en yakın komşu blokları içeriyorsa pixel modunu seçer.
Bunların dışındaki her şey photo modunda işlenir.

**GIF'ler**: kareler tarayıcının gösterdiği şekilde (bütün disposal yöntemleriyle) birleştirilir,
paralel gruplar hâlinde iyileştirilir, NeuQuant ile renk sayısı yeniden indirgenir ve orijinal kare
süreleri ve döngü sayısıyla yazılır. Saydamlık içermeyen animasyonlarda yalnızca önceki kareye göre
değişen bölge kaydedilir, böylece dosya boyutu küçük kalır.

## Kütüphane olarak kullanım

```rust
use pixelift::{Mode, Options, Size};

let img = pixelift::io::load("girdi.jpg")?;
let options = Options {
    mode: Mode::Auto,
    size: Size::Scale(2.0),
    deblock: Some(0.5),
    ..Options::default()
};
let out = pixelift::process(&img, &options)?;
out.save("cikti.png")?;
```

## Sınırlamalar

- pixelift klasik sinyal işleme algoritmaları kullanır. Görselleri daha net ve temiz yapar, ama
  yapay zekâ tabanlı süper çözünürlük (ör. Real-ESRGAN) gibi hiç var olmamış ayrıntı üretemez.
  İsteğe bağlı bir yapay zekâ altyapısı yol haritasında.
- Meta veriler (EXIF, ICC profilleri) çıktıya kopyalanmaz.
- Animasyonlu WebP ve APNG dosyaları sabit görsel olarak (ilk kare) okunur.
- WebP çıktısı kayıpsızdır.

## Katkı

Hata bildirimleri ve pull request'ler memnuniyetle karşılanır. PR göndermeden önce lütfen şunları
çalıştırın:

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Lisans

[MIT](LICENSE)
