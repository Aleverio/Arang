# Catatan Rilis Arang

File ini dibaca oleh `.github/workflows/build-release.yml` lewat `scripts/release-notes.sh`.
Bagian yang dipakai adalah bagian dengan judul `## <versi>` yang sama dengan versi di
`Cargo.toml` saat rilis dibuat. Isinya dipakai sebagai deskripsi GitHub Release, lalu
workflow menambahkan daftar aset hasil build dan catatan otomatis dari GitHub.

Tulis deskripsi dalam Bahasa Indonesia. Gunakan bullet point yang menjelaskan dampak
bagi pengguna, bukan detail internal saja.

## 0.1.16

- Memperbaiki `ar --update`: pembaruan kini menemukan biner di dalam folder
  `arang-v<versi>-<target>/` pada arsip rilis, sehingga self-update benar-benar
  berhasil dan tidak lagi berhenti dengan galat "Could not find the required path".

## 0.1.15

- Rilis kini otomatis: cukup menaikkan `version` di `Cargo.toml` dan push ke `main`.
- GitHub Actions membuat tag `vX.Y.Z`, membangun semua bundle, lalu menerbitkan rilis
  dengan aset lengkap untuk Linux, macOS, dan Windows.
- Deskripsi rilis diambil dari file ini, ditambah daftar aset yang benar-benar
  dihasilkan oleh build. `ar --update` kini punya aset yang bisa dipasang.

## 0.1.14

- Menambahkan pembatasan akses filesystem untuk plugin: capability
  `fs.read:<folder>`, `fs.write:<folder>`, dan `fs.list:<folder>`.
- Plugin tidak bisa keluar dari folder yang diizinkan lewat `../` maupun symlink.
- Capability lama tanpa prefix tetap berlaku seperti sebelumnya.

## 0.1.13

- Perintah Lua kini didaftarkan ke registry perintah di inti editor.
- Validasi argumen dan izin capability diperiksa sebelum perintah dijalankan.
- Daftar deskripsi perintah kini berasal dari satu sumber yang sama.

## 0.1.12

- Event Lua kini melewati bus event di inti editor.
- Langganan event bisa dijeda, dilanjutkan, dan dibersihkan saat modul dimuat ulang.
- Event tidak dikirim dua kali ke hook lama.

## 0.1.11

- Menambahkan registry metadata perintah dan capability filesystem berscope.
- Mendaftarkan perintah duplikat kini ditolak, sehingga plugin tidak bisa menimpa
  perintah milik plugin lain tanpa sengaja.

## 0.1.10

- Menambahkan bus event bertipe di inti editor dengan siklus langganan yang jelas:
  berlangganan, menjeda, melanjutkan, mengubah filter, dan membersihkan berdasarkan
  pemilik.
- Pengiriman event memiliki batas rekursi sehingga plugin tidak bisa memicu loop
  tak hingga.

## 0.1.9

- Memperbaiki `redo` setelah beberapa ketikan digabung menjadi satu langkah undo.
