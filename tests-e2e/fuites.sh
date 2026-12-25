#!/usr/bin/env bash
# Preuve au niveau du système : le navigateur tourne dans un réseau isolé dont la seule sortie est une
# interface qui ne mène nulle part, et le noyau note chaque destination. À lancer en root :
#   tests-e2e/fuites.sh DOSSIER_ESSAIS [UTILISATEUR]
# Le témoin, en direct, prouve que la mesure voit bien les fuites.
set -euo pipefail
dossier=$(realpath "$1")
utilisateur=${2:-nobody}
ici=$(dirname "$(realpath "$0")")
espace=fuites-$$
node=$(command -v node)
travail=$(mktemp -d)
chown "$utilisateur" "$travail"

mkdir -p "/etc/netns/$espace"
echo "nameserver 10.99.0.53" > "/etc/netns/$espace/resolv.conf"
ip netns add "$espace"
# Un processus peut finir entre la liste et le kill : sans « || : », un essai réussi rendrait un échec.
trap 'ip netns pids "$espace" | xargs -r kill -9 || :; ip netns del "$espace"; rm -rf "/etc/netns/$espace" "$travail"' EXIT
dans() { ip netns exec "$espace" "$@"; }

dans ip link set lo up
dans ip link add sortie type veth peer name neant
dans ip link set neant up
dans ip addr add 10.99.0.1/24 dev sortie
dans ip link set sortie up
dans ip route add default via 10.99.0.2
if [ -e /proc/net/if_inet6 ]; then
  dans ip -6 addr add fd99::1/64 dev sortie nodad
  dans ip -6 route add default via fd99::2
else
  echo "IPv6 absent de ce noyau : seul IPv4 est mesuré"
fi
dans nft -f - <<'REGLES'
table inet mesure {
  set v4 { type ipv4_addr . inet_proto . inet_service; flags dynamic; }
  set v6 { type ipv6_addr . inet_proto . inet_service; flags dynamic; }
  set dns_local { type ipv4_addr . inet_proto . inet_service; flags dynamic; }
  counter total {}
  chain sortie {
    type filter hook output priority 0;
    oifname "lo" th dport { 53, 5353 } add @dns_local { ip daddr . meta l4proto . th dport }
    oifname "lo" accept
    meta l4proto { icmp, icmpv6, igmp } accept
    counter name total
    add @v4 { ip daddr . meta l4proto . th dport }
    add @v6 { ip6 daddr . meta l4proto . th dport }
  }
}
REGLES

phase() {
  dans runuser -u "$utilisateur" -- env HOME="$travail" TMPDIR="$travail" XDG_RUNTIME_DIR="$travail" \
    xvfb-run -a "$node" "$ici/tor.mjs" "$1" "$dossier"
}
sorties() { dans nft list table inet mesure | tr '\n' ' ' | grep -oE 'elements = \{[^}]*\}' || true; }

phase tor
vues=$(sorties)
paquets=$(dans nft list counter inet mesure total | grep -oE 'packets [0-9]+')
echo "Hors du proxy, fenêtre Tor : ${paquets}. ${vues:-Aucune destination.}"
[ -z "$vues" ] && [ "$paquets" = "packets 0" ] || { echo "ÉCHEC : fuite"; exit 1; }

phase bascule
phase temoin
vues=$(sorties)
echo "Témoin en direct : $vues"
for attendu in "10.99.0.53 . udp . 53" "10.99.0.2 . udp . 3478"; do
  [[ "$vues" == *"$attendu"* ]] || { echo "ÉCHEC : la mesure n'a pas vu $attendu"; exit 1; }
done
echo "ok   aucune fuite de la fenêtre Tor, et le témoin est bien détecté"
