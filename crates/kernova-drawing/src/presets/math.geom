# Equation signs.

shape mathPlus
adj adj1=23520
t = ss * pin(0, adj1, 73490)/2e5
dx = w * 0.36745
dy = h * 0.36745
text cx-dx,cy-t,cx+dx,cy+t
drag 0,cy-t : adj1 0..73490
site 0 cx+dx,cy
site 90 cx,cy+dy
site 180 cx-dx,cy
site 270 cx,cy-dy
path
  M cx-dx,cy-t L cx-t,cy-t cx-t,cy-dy cx+t,cy-dy cx+t,cy-t cx+dx,cy-t cx+dx,cy+t cx+t,cy+t
  cx+t,cy+dy cx-t,cy+dy cx-t,cy+t cx-dx,cy+t Z

shape mathMinus
adj adj1=23520
t = h * pin(0, adj1, 1e5)/2e5
dx = w * 0.36745
text cx-dx,cy-t,cx+dx,cy+t
drag 0,cy-t : adj1 0..1e5
site 0 cx+dx,cy
site 90 cx,cy+t
site 180 cx-dx,cy
site 270 cx,cy-t
path
  R cx-dx,cy-t,cx+dx,cy+t

shape mathMultiply
adj adj1=23520
t = ss * pin(0, adj1, 51965)/2e5
aim = atan2(h, w)
long = hypot(w, h)
in = (long - long*0.51965)/2
xm = cos(aim) * in
ym = sin(aim) * in
xa = xm - sin(aim)*t
ya = ym + cos(aim)*t
xb = xm + sin(aim)*t
yb = ym - cos(aim)*t
yc = yb + (cx - xb)*tan(aim)
xl = xa + (cy - ya)/tan(aim)
text xa,yb,w-xa,h-yb
drag 0,ya : adj1 0..51965
site 180 xm,ym
site 270 w-xm,ym
site 0 w-xm,h-ym
site 90 xm,h-ym
path
  M xa,ya L xb,yb cx,yc w-xb,yb w-xa,ya w-xl,cy w-xa,h-ya w-xb,h-yb cx,h-yc xb,h-yb
  xa,h-ya xl,cy Z

shape mathDivide
adj adj1=23520 adj2=5880 adj3=11760
a1 = pin(1000, adj1, 36745)
most3 = min((73490 - a1)/4, 36745*w/h)
a3 = pin(1000, adj3, most3)
most2 = 73490 - 4*a3 - a1
a2 = pin(0, adj2, most2)
t = h * a1/2e5
gap = h * a2/1e5
r = h * a3/1e5
dx = w * 0.36745
y = cy - t - gap - r
text cx-dx,cy-t,cx+dx,cy+t
drag 0,cy-t : adj1 1000..36745
drag w,y+r : adj2 0..most2
drag cx-r,0 : adj3 1000..most3
site 0 cx+dx,cy
site 90 cx,h-(y-r)
site 180 cx-dx,cy
site 270 cx,y-r
path
  E cx,y,r,r E cx,h-y,r,r R cx-dx,cy-t,cx+dx,cy+t

shape mathEqual
adj adj1=23520 adj2=11760
a1 = pin(0, adj1, 36745)
most2 = 1e5 - 2*a1
a2 = pin(0, adj2, most2)
t = h * a1/1e5
gap = h * a2/2e5
dx = w * 0.36745
text cx-dx,cy-gap-t,cx+dx,cy+gap+t
drag 0,cy-gap-t : adj1 0..36745
drag w,cy-gap : adj2 0..most2
site 0 cx+dx,cy-gap-t/2
site 0 cx+dx,cy+gap+t/2
site 90 cx,cy+gap+t
site 180 cx-dx,cy-gap-t/2
site 180 cx-dx,cy+gap+t/2
site 270 cx,cy-gap-t
path
  R cx-dx,cy-gap-t,cx+dx,cy-gap R cx-dx,cy+gap,cx+dx,cy+gap+t

shape mathNotEqual
adj adj1=23520 adj2=6600000 adj3=11760
a1 = pin(0, adj1, 5e4)
lean = pin(4200000, adj2, 6600000)/6e4
most3 = 1e5 - 2*a1
a3 = pin(0, adj3, most3)
t = h * a1/1e5
gap = h * a3/2e5
dx = w * 0.36745
y1 = cy - gap - t
y2 = cy - gap
y3 = cy + gap
y4 = cy + gap + t
# The slash: `reach` across over half the height, `wide` along a level cut.
reach = cy * tan(lean - 90)
long = hypot(reach, cy)
wide = t * long/cy
k = reach/cy
xt = cx + reach - wide/2
xc = xt + wide
cut = t*cy/long
lift = t*reach/long
tl = if(lean-90, xt, xc - cut)
tr = if(lean-90, xt + cut, xc)
sl = if(lean-90, 0, -lift)
sr = if(lean-90, lift, 0)
text cx-dx,y1,cx+dx,y4
drag 0,y1 : adj1 0..5e4
drag (tl+tr)/2,0 : adj2 4200000..6600000
drag w,y2 : adj3 0..most3
site 0 cx+dx,(y1+y2)/2
site 0 cx+dx,(y3+y4)/2
site 90 w-(tl+tr)/2,h-(sl+sr)/2
site 180 cx-dx,(y1+y2)/2
site 180 cx-dx,(y3+y4)/2
site 270 (tl+tr)/2,(sl+sr)/2
path
  M cx-dx,y1 L xt-k*y1,y1 tl,sl tr,sr xc-k*y1,y1 cx+dx,y1 cx+dx,y2 xc-k*y2,y2 xc-k*y3,y3
  cx+dx,y3 cx+dx,y4 xc-k*y4,y4 w-tl,h-sl w-tr,h-sr xt-k*y4,y4 cx-dx,y4 cx-dx,y3 xt-k*y3,y3
  xt-k*y2,y2 cx-dx,y2 Z
