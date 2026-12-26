# The AUR package (`pill-bin`)

`pill-bin` installs Pill's desktop app on Arch Linux and Omarchy, on x86_64 and aarch64, from the `.deb`
packages of a stable release. Its files are the `.deb`'s own, owned by pacman: the programs in `/usr/bin`,
libkrun and Pill's own Cua Driver in `/usr/lib/pill`. The app does not replace itself there: a new version
comes with the package.

- [`PKGBUILD.tmpl`](PKGBUILD.tmpl) and [`.SRCINFO.tmpl`](.SRCINFO.tmpl) are the package, for any version.
- [`render-aur-pkgbuild.sh`](../../scripts/render-aur-pkgbuild.sh) fills them in for one release.
- [`tests/aur-pkgbuild.sh`](../../scripts/tests/aur-pkgbuild.sh) tests both.

Change the two templates together: `.SRCINFO` must be what `makepkg --printsrcinfo` prints for the
`PKGBUILD`, byte for byte. Never edit the rendered files in the AUR by hand.

## Publishing a release

makepkg holds each `.deb` it downloads to the SHA-256 written in the `PKGBUILD`, and checks nothing else, so
the check is made before the package is written. The renderer writes nothing unless the manifest's signature,
each `.deb`'s size and SHA-256, their version and their provenance, from the commit the signed manifest
names, all verify. It needs `gh` and `pill-release` on `PATH` (or `--pill-release <bin>`). Only stable
releases go to the AUR; a pre-release is refused.

From a checkout of this repository, once the release is published:

```sh
v=1.2.3
gh release download "v$v" --repo pill-tech/pill --dir aur-debs --pattern "Pill-v$v-linux-*.deb" \
  --pattern 'manifest.json*' --pattern slsa-provenance.sigstore.json
git clone ssh://aur@aur.archlinux.org/pill-bin.git aur-pill-bin
bash pill/scripts/render-aur-pkgbuild.sh \
  --deb-x86_64 "aur-debs/Pill-v$v-linux-x86_64.deb" --deb-aarch64 "aur-debs/Pill-v$v-linux-aarch64.deb" \
  --manifest aur-debs/manifest.json --sig aur-debs/manifest.json.sig --version "$v" \
  --commit "$(git rev-parse "v$v^{commit}")" --bundle aur-debs/slsa-provenance.sigstore.json \
  --deny-self-hosted-runners --out-dir aur-pill-bin
```

`--commit` also requires that commit to be the tag's. Then build what was rendered in Arch Linux itself
(Docker; it also installs the x86_64 package in the container):

```sh
bash pill/scripts/tests/aur-pkgbuild.sh --arch aur-pill-bin aur-debs
```

and publish it. The AUR takes the `master` branch alone, and only from an SSH key of one of the package's
maintainers:

```sh
git -C aur-pill-bin add PKGBUILD .SRCINFO
git -C aur-pill-bin commit -m "pill-bin $v-$(sed -n 's/^pkgrel=//p' aur-pill-bin/PKGBUILD)"
git -C aur-pill-bin push origin HEAD:master
```

When the package changes and the release does not, render the same version with `--pkgrel 2` (then 3, and so
on). A new version starts at 1 again. The release is verified again then, so its signed manifest must still
be in date: it expires 30 days after it was signed, unless it was signed for longer.

The renderer's other form, `--sha256-x86_64` and `--sha256-aarch64`, or `--sums`, takes the checksums on
trust and is for tests alone.

## Testing a change

```sh
bash pill/scripts/tests/aur-pkgbuild.sh          # offline; CI runs it
bash pill/scripts/tests/aur-pkgbuild.sh --arch   # in archlinux:latest: makepkg, on stand-in .debs
```

## AppArmor

The package puts the Isolated VM's profile in `/etc/apparmor.d/pill-vm-krun`, but unlike the `.deb` it does
not load it. Where AppArmor is on, it is loaded at the next start, or at once with:

```sh
sudo apparmor_parser -r /etc/apparmor.d/pill-vm-krun
```
