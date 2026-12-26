case $ORDO_INPUT_TARGET in
beta) used=91 ;;
*) used=12 ;;
esac
ordo_gate percent "$used"
ordo_info free "$((100 - used)) percent"
