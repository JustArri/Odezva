// KiCad boards the tests import, written as KiCad 9 saves them.

/** A 10 mm square board with resistor R1 (0603, 50 Ω) in its middle, between two traces. */
export const resistorBoard = `(kicad_pcb (version 20241229) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (setup (stackup
    (layer "F.Cu" (type "copper"))
    (layer "dielectric 1" (type "core") (thickness 0.8) (material "FR4") (epsilon_r 4.4) (loss_tangent 0.02))
    (layer "B.Cu" (type "copper"))))
  (net 0 "") (net 1 "IN") (net 2 "OUT")
  (gr_rect (start 0 0) (end 10 10) (layer "Edge.Cuts"))
  (segment (start 0 5) (end 4.225 5) (width 0.5) (layer "F.Cu") (net 1 "IN"))
  (segment (start 5.775 5) (end 10 5) (width 0.5) (layer "F.Cu") (net 2 "OUT"))
  (footprint "R_0603" (layer "F.Cu") (at 5 5)
    (property "Reference" "R1") (property "Value" "50")
    (pad "1" smd rect (at -0.775 0) (size 0.9 0.95) (layers "F.Cu" "F.Mask") (net 1 "IN"))
    (pad "2" smd rect (at 0.775 0) (size 0.9 0.95) (layers "F.Cu" "F.Mask") (net 2 "OUT"))))
`;
