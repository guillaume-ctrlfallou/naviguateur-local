#!/usr/bin/env bash
# Compile notre CEF pour Windows : la version de CEF_VERSION, plus
# decodeurs-windows.patch, qui lit H.264 et AAC avec les décodeurs de Windows.
# FFmpeg garde sa configuration « Chromium », sans décodeur H.264 ni AAC : aucun
# décodeur breveté n'est livré. Voir docs/architecture.md, « Notre moteur ».
#
# Lancé par .github/workflows/moteur.yml, où la compilation est une chaîne de
# travaux de six heures au plus. Chaque commande est une étape d'un travail :
#
#   print-config, prepare, find-objects, fetch   préparer (premier travail)
#   restore                 reprendre l'arbre du travail précédent
#   build                   ninja, jusqu'à la fin du temps imparti
#   check-codecs            vérifier que FFmpeg n'a pas de décodeur breveté
#   distrib                 cef_binary_<version>_windows64_minimal.tar.bz2
#   save                    emballer l'arbre pour le travail suivant
#   save-objects, drop-objects   garder les objets pour la prochaine version
#   drop-artifacts <préfixe>     effacer des artefacts de l'exécution
#
# Réglages par l'environnement : JOB_START (secondes), BUILD_UNTIL_MINUTE (300).
#
# Adapté de scripts/cef-build.sh de https://github.com/KodeinKoders/BoCEFwPC
# (commit b4fac12), lui-même adapté de qinuoyun/bottreas-cef et de
# dpfaffenbauer/OpenArch. Licence MIT, voir LICENSE-MIT.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PLATFORM=windows64
STATE_DIR="${RUNNER_TEMP:-/tmp}/cef-state"
DIST_DIR="${RUNNER_TEMP:-/tmp}/cef-distrib"
OBJECTS_DIR="${RUNNER_TEMP:-/tmp}/cef-objects"

# Test data that CEF never builds, dropped after configuring to shrink the tree
# that every job packs and unpacks (see prune).
PRUNE_DIRS="third_party/blink/web_tests chrome/test/data content/test/data"

# Les décodeurs H.264 et AAC de FFmpeg, que seule sa configuration « Chrome »
# compile : ils ne doivent pas être dans le moteur.
CODEC_SOURCES="libavcodec/h264dec.c libavcodec/aac/aacdec_float.c"

# Les sources que notre correctif change, compilées en premier : une erreur
# coûte une heure et non une journée.
PATCHED_SOURCES="media/base/supported_types.cc media/filters/win/media_foundation_audio_decoder.cc"

output() {
  echo "$1"
  if [[ -n "${GITHUB_OUTPUT:-}" ]]; then echo "$1" >> "$GITHUB_OUTPUT"; fi
}

fail() {
  echo "::error::$*" >&2
  exit 1
}

sha256() {
  if command -v shasum > /dev/null; then shasum -a 256 "$@"; else sha256sum "$@"; fi
}

tar_cmd() {
  # GNU tar: save needs --remove-files, which macOS's bsdtar does not have.
  if command -v gtar > /dev/null; then gtar "$@"; else tar "$@"; fi
}

# ---------------------------------------------------------------------------
# The version

# Reads CEF_VERSION (150.0.24+g62e98ba+chromium-150.0.7871.289), and the branch
# (7871) and the commit (62e98ba) from it.
load_version() {
  local pattern='^[0-9]+\.[0-9]+\.[0-9]+\+g[0-9a-f]+\+chromium-[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$' commit
  CEF_VERSION="${CEF_VERSION:-$(tr -d '[:space:]' < "$ROOT/CEF_VERSION")}"
  [[ $CEF_VERSION =~ $pattern ]] || fail "CEF_VERSION '$CEF_VERSION' is not a CEF version (150.0.24+g62e98ba+chromium-150.0.7871.289)."
  CHROMIUM_VERSION="${CEF_VERSION##*+chromium-}"
  # CEF names its release branches after Chromium's build number (7871) ...
  CEF_BRANCH="${CEF_BRANCH:-$(echo "$CHROMIUM_VERSION" | cut -d. -f3)}"
  # ... and its versions after the commit ("+g62e98ba+").
  commit="${CEF_VERSION#*+g}"
  CEF_COMMIT="${CEF_COMMIT:-${commit%%+*}}"
}

load_platform() {
  # shellcheck source=windows.sh
  source "$ROOT/windows.sh"
  SRC="$WORK/chromium/src"
  OUT="$SRC/out/$OUT_CONFIG"
  NINJA="$SRC/third_party/ninja/ninja"
  DIST_NAME="cef_binary_${CEF_VERSION}_${PLATFORM}_minimal"
  # The artifact of the objects that the next build of the branch starts from.
  OBJECTS_NAME="cef-objects-$PLATFORM-$CEF_BRANCH"
  export PATH="$WORK/depot_tools:$PATH"
}

disk() {
  df -h "$(dirname "$WORK")" | awk 'NR == 2 { print $4 " free of " $2 }'
}

# The GN args of the build. CEF adds what it requires itself (gn_args.py:
# is_component_build=false, enable_widevine and so on); these are on top.
gn_defines() {
  # H.264 and AAC are parsed, but only Windows decodes them: FFmpeg without its
  # decoders, no OpenH264 encoder, and no software fallback announced to sites.
  echo "is_official_build=true proprietary_codecs=true ffmpeg_branding=Chromium" \
    "enable_ffmpeg_video_decoders=false media_use_openh264=false" \
    "symbol_level=0 treat_warnings_as_errors=false"
}

# ---------------------------------------------------------------------------
# The stages

print_config() {
  echo "CEF:        $CEF_VERSION"
  echo "Branch:     $CEF_BRANCH"
  echo "Commit:     $CEF_COMMIT"
  echo "Platform:   $PLATFORM"
  echo "Tree:       $WORK"
  echo "Output:     $OUT"
  echo "Targets:    ${BUILD_TARGETS[*]}"
  echo "Archive:    $DIST_NAME.tar.bz2"
  echo "GN_DEFINES: $(gn_defines)"
  echo "Objects:    $OBJECTS_NAME"
}

prepare() {
  echo "Disk: $(disk)"
  platform_prepare
  echo "Disk: $(disk)"
}

fetch() {
  local actual
  echo "CEF $CEF_VERSION for $PLATFORM: branch $CEF_BRANCH, commit $CEF_COMMIT"
  mkdir -p "$WORK"
  curl -fsSL -o "$WORK/automate-git.py" \
    "https://raw.githubusercontent.com/chromiumembedded/cef/$CEF_BRANCH/tools/automate/automate-git.py"

  # CEF's own checkout tool: depot_tools, CEF at the commit, the Chromium that
  # CEF names in CHROMIUM_BUILD_COMPATIBILITY.txt (without its git history,
  # which saves tens of GB) and Chromium's hooks (clang, rust...). It would also
  # build, but cannot stop and carry on, so that is done below.
  "$PY" "$WORK/automate-git.py" --download-dir="$WORK" \
    --depot-tools-dir="$WORK/depot_tools" --branch="$CEF_BRANCH" \
    --checkout="$CEF_COMMIT" --no-chromium-history --with-pgo-profiles \
    "$ARCH_FLAG" --no-debug-build --no-build --no-distrib
  # automate-git.py works on a clone of its own; src/cef is a copy of it.
  rm -rf "$WORK/cef"

  # The version is computed from git, as make_distrib.py will do it; it names
  # the archive, so a mismatch is better found now than in a day.
  actual="$("$PY" "$SRC/cef/tools/cef_version.py" current | tr -d '\r')"
  [[ "$actual" == "$CEF_VERSION" ]] || fail "The checkout is CEF $actual, not $CEF_VERSION."

  git -C "$SRC" -c core.autocrlf=false apply --verbose "$ROOT/decodeurs-windows.patch"

  platform_after_checkout

  # The output directory of the last build, which gn gen updates below.
  local objects=false
  if restore_objects; then objects=true; fi

  # What automate-git.py does before it builds: translate CEF's API files,
  # apply CEF's patches to Chromium, write args.gn and run gn gen. Only the
  # one Release configuration.
  (cd "$SRC/cef" && env GN_DEFINES="$(gn_defines)" GN_OUT_CONFIGS="$OUT_CONFIG" \
    "$ARCH_ENV=1" "$PY" tools/gclient_hook.py)
  cat "$OUT/args.gn"
  grep -q 'proprietary_codecs *= *true' "$OUT/args.gn" || fail "args.gn lacks proprietary_codecs = true."
  grep -q 'ffmpeg_branding *= *"Chromium"' "$OUT/args.gn" || fail "args.gn lacks ffmpeg_branding = \"Chromium\"."
  check_configured_codecs

  # Once everything that writes into the sources has run (CEF's patches, its
  # generated files): the unchanged files get back the times they had when
  # those objects were built.
  if [[ $objects == true ]]; then
    "$PY" "$ROOT/source-times.py" apply "$SRC" "$OBJECTS_DIR/sources.gz"
    rm -rf "$OBJECTS_DIR"
  fi

  regenerate
  prune
  count_steps
  echo "Disk: $(disk)"
}

# Lets ninja run gn again if what gn read is newer than the build files, as the
# files that source-times.py did not know are: a dry run (prune, count_steps)
# stops once it has regenerated them, as if that were the only step.
regenerate() {
  "$NINJA" -C "$OUT" build.ninja
}

# What the objects depend on and ninja does not watch: the compilers, and the
# headers that the compile commands take as the system's, which the depfiles
# leave out (-MMD, /showIncludes:user). Objects whose key differs are not used.
toolchain_key() {
  local sysroots="$SRC/build/linux/sysroot_scripts/sysroots.json"
  echo "branch $CEF_BRANCH"
  grep -hE '^(CLANG|RUST)_(SUB_)?REVISION =' \
    "$SRC/tools/clang/scripts/update.py" "$SRC/tools/rust/update_rust.py" || true
  # Chromium's own C++ library, included with -isystem.
  grep -E "^  '(libcxx|libcxxabi|libunwind|llvm_libc)_revision'" "$SRC/DEPS" || true
  if [[ -f "$sysroots" ]]; then echo "sysroots $(sha256 < "$sysroots" | cut -d' ' -f1)"; fi
  platform_toolchain_key
}

# Unpacks into OUT the output directory that save-objects packed into
# OBJECTS_DIR, if there is one and it was built with the same toolchains. Fails
# when the build has to start from nothing.
restore_objects() {
  if [[ ! -f "$OBJECTS_DIR/SHA256SUMS" ]]; then
    echo "No objects of a previous build: building everything."
    return 1
  fi
  if [[ "$(cat "$OBJECTS_DIR/toolchain.txt")" != "$(toolchain_key)" ]]; then
    echo "::warning::The objects of the previous build were built with other toolchains: building everything."
    diff "$OBJECTS_DIR/toolchain.txt" <(toolchain_key) || true
    rm -rf "$OBJECTS_DIR"
    return 1
  fi
  # Not a reason to build everything, but one to expect more steps than the
  # change of version explains, should a path of the tree be in some command.
  if [[ "$(cat "$OBJECTS_DIR/work.txt")" != "$WORK" ]]; then
    echo "::warning::The objects were built in $(cat "$OBJECTS_DIR/work.txt"), this tree is $WORK."
  fi
  rm -rf "$OUT"
  if ! unpack "$OBJECTS_DIR" objects "$SRC/out" || [[ ! -f "$OUT/build.ninja" ]]; then
    echo "::warning::The objects of the previous build could not be unpacked: building everything."
    rm -rf "$OUT" "$OBJECTS_DIR"
    return 1
  fi
  echo "Unpacked the objects of the previous build. Disk: $(disk)"
}

# How many steps ninja has to run, and why, in the log and in the job's
# summary: the whole build, or what changed since the objects of the previous
# one. At most: a dry run cannot know which generated files come out the same,
# and spare what depends on them (restat).
count_steps() {
  local plan="${RUNNER_TEMP:-/tmp}/ninja-plan.txt" explain="${RUNNER_TEMP:-/tmp}/ninja-explain.txt" steps
  if ! "$NINJA" -C "$OUT" -n -d explain "${BUILD_TARGETS[@]}" > "$plan" 2> "$explain"; then
    grep -v '^ninja explain: ' "$explain" | tail -n 20
    fail "ninja's dry run failed."
  fi
  steps="$(grep -c '^\[' "$plan" || true)"
  echo "Ninja has at most $steps steps to run. The first ones:"
  grep '^\[' "$plan" | head -n 40 || true
  if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
    echo "Ninja has at most **$steps** steps to run for ${BUILD_TARGETS[*]}." >> "$GITHUB_STEP_SUMMARY"
  fi
  "$PY" "$ROOT/ninja-explain.py" "$explain" ${GITHUB_STEP_SUMMARY:+"$GITHUB_STEP_SUMMARY"} ||
    echo "::warning::Could not sum up why ninja runs its steps."
}

# Moves PRUNE_DIRS out of the tree unless gn read files from them, then lets
# ninja check (dry run) that the build needs nothing that went with them. If it
# does, everything is put back.
prune() {
  local trash="$WORK/pruned" dir
  mkdir -p "$trash"
  for dir in $PRUNE_DIRS; do
    [[ -d "$SRC/$dir" ]] || continue
    if grep -qF "../../$dir/" "$OUT/build.ninja.d"; then
      echo "Keeping $dir: gn reads files from it"
      continue
    fi
    mkdir -p "$trash/$(dirname "$dir")"
    mv "$SRC/$dir" "$trash/$dir"
  done
  if "$NINJA" -C "$OUT" -n "${BUILD_TARGETS[@]}" > /dev/null; then
    rm -rf "$trash"
    return
  fi
  echo "::warning::The build needs files from $PRUNE_DIRS; keeping them."
  for dir in $PRUNE_DIRS; do
    if [[ -d "$trash/$dir" ]]; then mv "$trash/$dir" "$SRC/$dir"; fi
  done
  rm -rf "$trash"
}

# Builds BUILD_TARGETS until BUILD_UNTIL_MINUTE minutes after JOB_START. Sets
# the step output "status" to "finished", or to "running" when the next job has
# to carry on.
build() {
  export DEPOT_TOOLS_UPDATE=0
  local stop budget stopped="${RUNNER_TEMP:-/tmp}/ninja-stopped" ninja_pid watchdog rc=0
  stop=$(( ${JOB_START:?JOB_START is required} + ${BUILD_UNTIL_MINUTE:-300} * 60 ))
  budget=$(( stop - $(date +%s) ))
  rm -f "$stopped"
  if (( budget < 600 )); then
    echo "Less than 10 minutes left, leaving the build to the next job"
    output status=running
    return
  fi
  echo "Building for at most $(( budget / 60 )) minutes. Disk: $(disk)"

  # Ninja carries on by design: stopped, the next job's ninja redoes only the
  # steps that did not finish. A watchdog stops it when the time is up.
  # The patched sources first ("^" is ninja's "first output of this source").
  # shellcheck disable=SC2086 # a list of words
  (
    export NINJA_STATUS="[%p %f/%t %e] "
    "$NINJA" -C "$OUT" -j "$(platform_cpus)" $(printf '../../%s^ ' $PATCHED_SOURCES) &&
      exec "$NINJA" -C "$OUT" -j "$(platform_cpus)" "${BUILD_TARGETS[@]}"
  ) &
  ninja_pid=$!
  (
    sleep "$budget"
    kill -0 "$ninja_pid" || exit 0
    touch "$stopped"
    kill -TERM "$ninja_pid"
    platform_stop_build
    # Ninja exits within seconds; this is only the backstop.
    sleep 600
    kill -KILL "$ninja_pid"
  ) 2> /dev/null &
  watchdog=$!
  wait "$ninja_pid" || rc=$?
  kill "$watchdog" 2> /dev/null || true
  wait "$watchdog" 2> /dev/null || true

  echo "Disk: $(disk)"
  if [[ -f "$stopped" ]]; then
    output status=running
  elif (( rc == 0 )); then
    output status=finished
  else
    fail "ninja failed with exit code $rc."
  fi
}

# Fails when the build files of FFmpeg compile one of the CODEC_SOURCES.
check_configured_codecs() {
  local source
  grep -rqsF --include='*.ninja' "third_party/ffmpeg/libavcodec/" "$OUT/obj/third_party/ffmpeg" ||
    fail "No FFmpeg source in its build files: nothing to check."
  for source in $CODEC_SOURCES; do
    if grep -rqsF --include='*.ninja' "third_party/ffmpeg/$source" "$OUT/obj/third_party/ffmpeg"; then
      fail "FFmpeg would be built with $source, a patented decoder."
    fi
    echo "Not configured: $source"
  done
}

# The same on what was compiled.
check_codecs() {
  local objects="$OUT/obj/third_party/ffmpeg" source name
  [[ -n "$(find "$objects" -name '*.obj' -print -quit)" ]] || fail "No object in $objects: FFmpeg was not built."
  for source in $CODEC_SOURCES; do
    name="$(basename "$source" .c)"
    [[ -z "$(find "$objects" -name "$name.obj" -print -quit)" ]] ||
      fail "FFmpeg was built with $source, a patented decoder."
    echo "Not compiled: $source"
  done
}

# Makes the minimal distribution, the same kind as cef-builds.spotifycdn.com
# serves, and puts it into DIST_DIR with its SHA-256 and the args.gn it was
# built with.
distrib() {
  export DEPOT_TOOLS_UPDATE=0
  local out="$WORK/distrib"
  rm -rf "$out" "$DIST_DIR"
  mkdir -p "$out" "$DIST_DIR"
  (cd "$SRC/cef/tools" && CEF_ARCHIVE_FORMAT=tar.bz2 "$PY" make_distrib.py \
    --output-dir="$out" --ninja-build "$ARCH_FLAG" --minimal --no-symbols --no-docs)
  [[ -f "$out/$DIST_NAME.tar.bz2" ]] || fail "Expected $DIST_NAME.tar.bz2, got: $(ls "$out")"
  mv "$out/$DIST_NAME.tar.bz2" "$DIST_DIR/"
  cp "$OUT/args.gn" "$DIST_DIR/$DIST_NAME.args.gn"
  (cd "$DIST_DIR" && sha256 "$DIST_NAME.tar.bz2" > "$DIST_NAME.tar.bz2.sha256")
  cat "$DIST_DIR/$DIST_NAME.tar.bz2.sha256"
  ls -lh "$DIST_DIR"
}

# Packs WORK into parts of 1 GB in STATE_DIR. Each file is deleted as soon as it
# is packed, so that the tree and its archive never need the disk at once.
save() {
  rm -rf "$STATE_DIR"
  mkdir -p "$STATE_DIR"
  pack "$STATE_DIR" cef "$(dirname "$WORK")" "$(basename "$WORK")"
  (cd "$STATE_DIR" && sha256 cef.tar.zst.part-* > SHA256SUMS)
  du -sh "$STATE_DIR"
}

# Unpacks what save packed.
restore() {
  unpack "$STATE_DIR" cef "$(dirname "$WORK")" || fail "Could not unpack the tree."
  [[ -d "$OUT" ]] || fail "The unpacked tree has no $OUT."
  platform_after_checkout
  echo "Disk: $(disk)"
}

# Packs the output directory and the list of the sources into OBJECTS_DIR, for
# the next build of the branch to start from (see fetch). In the last job, once
# the distribution is uploaded: OUT is deleted as it is packed. Sets the step
# outputs "saved" and "name", the artifact's. It starts at most a few minutes
# after BUILD_UNTIL_MINUTE, and its step's timeout keeps the job within 360.
save_objects() {
  output "name=$OBJECTS_NAME"
  rm -rf "$OBJECTS_DIR"
  mkdir -p "$OBJECTS_DIR"
  toolchain_key > "$OBJECTS_DIR/toolchain.txt"
  echo "$WORK" > "$OBJECTS_DIR/work.txt"
  "$PY" "$ROOT/source-times.py" record "$SRC" "$OBJECTS_DIR/sources.gz"
  pack "$OBJECTS_DIR" objects "$SRC/out" "$OUT_CONFIG"
  (cd "$OBJECTS_DIR" && sha256 toolchain.txt work.txt sources.gz objects.tar.zst.part-* > SHA256SUMS)
  du -sh "$OBJECTS_DIR"
  output saved=true
}

# Packs <parent>/<name> into parts of 1 GB, <dir>/<archive>.tar.zst.part-*.
# Each file is deleted as soon as it is packed, so that the tree and its archive
# never need the disk at once. zstd writes one file, which split cuts once it is
# written: in Git Bash, zstd writing into a pipe to split took twice as long
# (39 minutes for a checkout of Windows, against 19).
pack() {
  local whole="$1/$2.tar.zst" parent="$3" name="$4"
  tar_cmd -C "$parent" --remove-files -cf - "$name" |
    zstd -q -T0 -10 --long=27 -o "$whole"
  split -b 1024m "$whole" "$whole.part-"
  rm "$whole"
}

# Unpacks what pack packed into <dir> into <dest>. Each part is deleted once it
# has been read.
unpack() {
  local dir="$1" whole="$1/$2.tar.zst" dest="$3" part rc=0 errors
  errors="$(mktemp)"
  (cd "$dir" && sha256 -c SHA256SUMS) || return 1
  mkdir -p "$dest"
  # The parts joined into one file, which zstd reads: through a pipe from cat,
  # Git Bash took twice as long to unpack (16 minutes against 8 on Windows).
  rm -f "$whole"
  for part in "$whole".part-*; do
    cat "$part" >> "$whole" || return 1
    rm "$part"
  done
  zstd -d -q --long=27 -c "$whole" | tar_cmd -C "$dest" -xf - 2> "$errors" || rc=$?
  rm -f "$whole"
  cat "$errors" >&2
  if (( rc != 0 )); then
    platform_restore_failed "$errors" "$dest" || { echo "tar failed (exit $rc)." >&2; return 1; }
  fi
}

# Deletes the artifacts of the run whose name starts with $1.
drop_artifacts() {
  local prefix="${1:?usage: compiler.sh drop-artifacts <name prefix>}" id
  gh api --paginate "repos/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID/artifacts" \
    --jq ".artifacts[] | select(.name | startswith(\"$prefix\")) | .id" |
    while read -r id; do
      gh api -X DELETE "repos/$GITHUB_REPOSITORY/actions/artifacts/$id"
      echo "Deleted artifact $id"
    done
}

# Sets the step output "run" to the run that saved the latest objects of the
# platform and branch, or to nothing, and "name" to their artifact's.
find_objects() {
  local run
  output "name=$OBJECTS_NAME"
  run="$(gh api "repos/$GITHUB_REPOSITORY/actions/artifacts?name=$OBJECTS_NAME&per_page=100" \
    --jq '[.artifacts[] | select(.expired | not)] | sort_by(.created_at) | last | .workflow_run.id // empty')"
  if [[ -n "$run" ]]; then
    echo "Starting from the objects $OBJECTS_NAME of run $run."
  else
    echo "No objects $OBJECTS_NAME: building everything."
  fi
  output "run=$run"
}

# Deletes the objects of the platform and branch that other runs saved, once
# this run has uploaded its own.
drop_objects() {
  local id
  gh api --paginate "repos/$GITHUB_REPOSITORY/actions/artifacts?name=$OBJECTS_NAME&per_page=100" \
    --jq ".artifacts[] | select(.workflow_run.id != ${GITHUB_RUN_ID:?}) | .id" |
    while read -r id; do
      gh api -X DELETE "repos/$GITHUB_REPOSITORY/actions/artifacts/$id"
      echo "Deleted artifact $id"
    done
}

# ---------------------------------------------------------------------------
# Running a stage

# Runs one stage with its output also in a log. When the stage fails, the end
# of that log goes into error annotations: they can be read without signing in
# to GitHub, the job logs cannot.
run_stage() {
  local log="${RUNNER_TEMP:-/tmp}/cef-stage.log" rc
  : > "$log"
  # Not "( ... ) || rc=$?": in that position bash ignores set -e inside the
  # subshell, and a failed command would not stop the stage.
  set +e
  ( set -e; "$@" ) > >(tee -a "$log") 2>&1
  rc=$?
  set -e
  sleep 1 # lets tee write the last lines
  if (( rc != 0 )); then annotate_failure "$1" "$rc" "$log"; fi
  return "$rc"
}

# An annotation shows about 4 KB, and a step keeps at most 10 of them: first the
# lines that look like errors, then the end of the log in pieces.
annotate_failure() {
  local stage="$1" rc="$2" log="$3" chunks="${RUNNER_TEMP:-/tmp}/cef-annotations" file
  rm -rf "$chunks"
  mkdir -p "$chunks"
  grep -aiE 'error|fatal|failed|traceback|exception|denied|not found|no such|timed out|cannot|could not' "$log" |
    grep -avE '^\s*$' | tail -n 40 | cut -c1-300 > "$chunks/0-errors" || true
  tail -n 120 "$log" | cut -c1-300 | split -b 3500 - "$chunks/1-tail-"
  for file in $(cd "$chunks" && find . -type f | sed 's|^\./||' | sort | tail -n 9); do
    [[ -s "$chunks/$file" ]] || continue
    echo "::error title=compiler.sh $stage failed (exit $rc), $file::$(sed -e 's/%/%25/g' -e 's/\r//g' "$chunks/$file" | awk '{ printf "%s%%0A", $0 }')"
  done
  if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
    { echo "### compiler.sh $stage failed (exit $rc)"; echo '```'; tail -n 200 "$log"; echo '```'; } >> "$GITHUB_STEP_SUMMARY"
  fi
}

stage="${1:-}"
case "$stage" in
  print-config | prepare | find-objects | fetch | restore | build | check-codecs | distrib | save | save-objects | drop-objects)
    load_version
    load_platform
    run_stage "$(echo "$stage" | tr - _)"
    ;;
  drop-artifacts) drop_artifacts "${2:-}" ;;
  *)
    echo "usage: $0 print-config|prepare|find-objects|fetch|restore|build|check-codecs|distrib|save|save-objects|drop-objects|drop-artifacts <prefix>" >&2
    exit 2
    ;;
esac
