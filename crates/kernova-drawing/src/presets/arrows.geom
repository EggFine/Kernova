# Block arrows. adj1 is how thick the shaft is, adj2 how wide or long the
# head, in shares of the shorter side (of the box across the arrow for the
# plain ones).

shape rightArrow
adj adj1=50000 adj2=50000
most2 = 1e5 * w/ss
a = pin(0, adj1, 1e5)/1e5
head = ss * pin(0, adj2, most2)/1e5
y = cy - cy*a
text 0,y,w-head*a,h-y
drag 0,y : adj1 0..1e5
drag w-head,0 : adj2 0..most2
site 270 w-head,0
site 180 0,cy
site 90 w-head,h
site 0 w,cy
path
  M 0,y L w-head,y w-head,0 w,cy w-head,h w-head,h-y 0,h-y Z

shape leftArrow
adj adj1=50000 adj2=50000
most2 = 1e5 * w/ss
a = pin(0, adj1, 1e5)/1e5
head = ss * pin(0, adj2, most2)/1e5
y = cy - cy*a
text head*a,y,w,h-y
drag w,y : adj1 0..1e5
drag head,0 : adj2 0..most2
site 270 head,0
site 180 0,cy
site 90 head,h
site 0 w,cy
path
  M 0,cy L head,0 head,y w,y w,h-y head,h-y head,h Z

shape upArrow
adj adj1=50000 adj2=50000
most2 = 1e5 * h/ss
a = pin(0, adj1, 1e5)/1e5
head = ss * pin(0, adj2, most2)/1e5
x = cx - cx*a
text x,head*a,w-x,h
drag x,h : adj1 0..1e5
drag 0,head : adj2 0..most2
site 270 cx,0
site 180 0,head
site 90 cx,h
site 0 w,head
path
  M 0,head L cx,0 w,head w-x,head w-x,h x,h x,head Z

shape downArrow
adj adj1=50000 adj2=50000
most2 = 1e5 * h/ss
a = pin(0, adj1, 1e5)/1e5
head = ss * pin(0, adj2, most2)/1e5
x = cx - cx*a
text x,0,w-x,h-head*a
drag x,0 : adj1 0..1e5
drag 0,h-head : adj2 0..most2
site 270 cx,0
site 180 0,h-head
site 90 cx,h
site 0 w,h-head
path
  M 0,h-head L x,h-head x,0 w-x,0 w-x,h-head w,h-head cx,h Z

shape stripedRightArrow
adj adj1=50000 adj2=50000
most2 = 84375 * w/ss
a = pin(0, adj1, 1e5)/1e5
head = ss * pin(0, adj2, most2)/1e5
y = cy - cy*a
x = ss * 5/32
text x,y,w-head*a,h-y
drag 0,y : adj1 0..1e5
drag w-head,0 : adj2 0..most2
site 270 w-head,0
site 180 0,cy
site 90 w-head,h
site 0 w,cy
path
  R 0,y,ss/32,h-y R ss/16,y,ss/8,h-y
  M x,y L w-head,y w-head,0 w,cy w-head,h w-head,h-y x,h-y Z

shape notchedRightArrow
adj adj1=50000 adj2=50000
most2 = 1e5 * w/ss
a = pin(0, adj1, 1e5)/1e5
head = ss * pin(0, adj2, most2)/1e5
y = cy - cy*a
text head*a,y,w-head*a,h-y
drag w,y : adj1 0..1e5
drag w-head,0 : adj2 0..most2
site 270 w-head,0
site 180 head*a,cy
site 90 w-head,h
site 0 w,cy
path
  M 0,y L w-head,y w-head,0 w,cy w-head,h w-head,h-y 0,h-y head*a,cy Z

shape leftRightArrow
adj adj1=50000 adj2=50000
most2 = 5e4 * w/ss
a = pin(0, adj1, 1e5)/1e5
head = ss * pin(0, adj2, most2)/1e5
y = cy - cy*a
text head*a,y,w-head*a,h-y
drag w-head,y : adj1 0..1e5
drag head,0 : adj2 0..most2
site 270 w-head,0
site 270 head,0
site 180 0,cy
site 90 head,h
site 90 w-head,h
site 0 w,cy
path
  M 0,cy L head,0 head,y w-head,y w-head,0 w,cy w-head,h w-head,h-y head,h-y head,h Z

shape upDownArrow
adj adj1=50000 adj2=50000
most2 = 5e4 * h/ss
a = pin(0, adj1, 1e5)/1e5
head = ss * pin(0, adj2, most2)/1e5
x = cx - cx*a
text x,head*a,w-x,h-head*a
drag x,head : adj1 0..1e5
drag 0,head : adj2 0..most2
site 270 cx,0
site 180 0,head
site 180 x,cy
site 180 0,h-head
site 90 cx,h
site 0 w,h-head
site 0 w-x,cy
site 0 w,head
path
  M 0,head L cx,0 w,head w-x,head w-x,h-head w,h-head cx,h 0,h-head x,h-head x,head Z

shape bentUpArrow
adj adj1=25000 adj2=25000 adj3=25000
t = ss * pin(0, adj1, 5e4)/1e5
half = ss * pin(0, adj2, 5e4)/1e5
head = ss * pin(0, adj3, 5e4)/1e5
xm = w - half
x1 = w - 2*half
y = h - t
text 0,y,xm+t/2,h
drag 0,y : adj1 0..5e4
drag x1,0 : adj2 0..5e4
drag w,head : adj3 0..5e4
site 270 xm,0
site 180 x1,head
site 180 0,(y+h)/2
site 90 (xm+t/2)/2,h
site 0 xm+t/2,(head+h)/2
site 0 w,head
path
  M 0,y L xm-t/2,y xm-t/2,head x1,head xm,0 w,head xm+t/2,head xm+t/2,h 0,h Z

shape leftUpArrow
adj adj1=25000 adj2=25000 adj3=25000
a2 = pin(0, adj2, 5e4)
most1 = a2 * 2
t = ss * pin(0, adj1, most1)/2e5
most3 = 1e5 - most1
head = ss * pin(0, adj3, most3)/1e5
half = ss * a2/1e5
xm = w - half
ym = h - half
text t*head/half,ym-t,xm,ym+t
drag xm-t,ym-t : adj1 0..most1
drag w-2*half,0 : adj2 0..5e4
drag w,head : adj3 0..most3
site 270 xm,0
site 180 w-2*half,head
site 270 head,h-2*half
site 180 0,ym
site 90 head,h
site 90 (head+xm+t)/2,ym+t
site 0 xm+t,(head+ym+t)/2
site 0 w,head
path
  M 0,ym L head,h-2*half head,ym-t xm-t,ym-t xm-t,head w-2*half,head xm,0 w,head
  xm+t,head xm+t,ym+t head,ym+t head,h Z

shape leftRightUpArrow
adj adj1=25000 adj2=25000 adj3=25000
a2 = pin(0, adj2, 5e4)
most1 = a2 * 2
t = ss * pin(0, adj1, most1)/2e5
most3 = (1e5 - most1)/2
head = ss * pin(0, adj3, most3)/1e5
half = ss * a2/1e5
ym = h - half
text t*head/half,ym-t,w-t*head/half,ym+t
drag cx-t,head : adj1 0..most1
drag cx-half,0 : adj2 0..5e4
drag w,head : adj3 0..most3
site 270 cx,0
site 180 cx-half,head
site 270 head,h-2*half
site 180 0,ym
site 90 head,h
site 90 cx,ym+t
site 90 w-head,h
site 0 w,ym
site 270 w-head,h-2*half
site 0 cx+half,head
path
  M 0,ym L head,h-2*half head,ym-t cx-t,ym-t cx-t,head cx-half,head cx,0 cx+half,head
  cx+t,head cx+t,ym-t w-head,ym-t w-head,h-2*half w,ym w-head,h w-head,ym+t head,ym+t head,h Z

shape quadArrow
adj adj1=22500 adj2=22500 adj3=22500
a2 = pin(0, adj2, 5e4)
most1 = a2 * 2
t = ss * pin(0, adj1, most1)/2e5
most3 = (1e5 - most1)/2
head = ss * pin(0, adj3, most3)/1e5
half = ss * a2/1e5
text t*head/half,cy-t,w-t*head/half,cy+t
drag cx-t,head : adj1 0..most1
drag cx-half,0 : adj2 0..5e4
drag w,head : adj3 0..most3
path
  M 0,cy L head,cy-half head,cy-t cx-t,cy-t cx-t,head cx-half,head cx,0 cx+half,head
  cx+t,head cx+t,cy-t w-head,cy-t w-head,cy-half w,cy w-head,cy+half w-head,cy+t
  cx+t,cy+t cx+t,h-head cx+half,h-head cx,h cx-half,h-head cx-t,h-head cx-t,cy+t
  head,cy+t head,cy+half Z

shape bentArrow
adj adj1=25000 adj2=25000 adj3=25000 adj4=43750
a2 = pin(0, adj2, 5e4)
most1 = a2 * 2
t = ss * pin(0, adj1, most1)/1e5
half = ss * a2/1e5
head = ss * pin(0, adj3, 5e4)/1e5
top = half - t/2
most4 = 1e5 * min(w - head, h - top)/ss
bend = ss * pin(0, adj4, most4)/1e5
in = max(bend - t, 0)
x = w - head
drag t,h : adj1 0..most1
drag x,2*half : adj2 0..5e4
drag x,0 : adj3 0..5e4
drag bend,0 : adj4 0..most4
site 270 x,0
site 90 x,2*half
site 90 t/2,h
site 0 w,half
path
  M 0,h L 0,top+bend A bend,bend,180,90 L x,top x,0 w,half x,2*half x,top+t t+in,top+t
  A in,in,270,-90 L t,h Z

shape uturnArrow
adj adj1=25000 adj2=25000 adj3=25000 adj4=43750 adj5=75000
a2 = pin(0, adj2, 25000)
most1 = a2 * 2
a1 = pin(0, adj1, most1)
most3 = (1e5 - a1*ss/h) * h/ss
a3 = pin(0, adj3, most3)
least5 = (a3 + a1) * ss/h
a5 = pin(least5, adj5, 1e5)
t = ss * a1/1e5
half = ss * a2/1e5
gap = half - t/2
y5 = h * a5/1e5
y4 = y5 - ss*a3/1e5
x9 = w - gap
most4 = 1e5 * min(x9/2, y4)/ss
bend = ss * pin(0, adj4, most4)/1e5
in = max(bend - t, 0)
x6 = w - 2*half
x7 = x6 + gap
drag t,h : adj1 0..most1
drag x6,h : adj2 0..25000
drag x6,y4 : adj3 0..most3
drag bend,0 : adj4 0..most4
drag w,y5 : adj5 least5..1e5
site 180 x6,y4
site 90 w-half,y5
site 0 w,y4
site 270 (t+x7)/2,0
site 90 t/2,h
path
  M 0,h L 0,bend A bend,bend,180,90 L x9-bend,0 A bend,bend,270,90 L x9,y4 w,y4 w-half,y5
  x6,y4 x7,y4 x7,t+in A in,in,0,-90 L t+in,t A in,in,270,-90 L t,h Z

# Arrows along an ellipse. The head's tip is `aim` past the end angle, on
# the shaft's middle line; its two back corners are half a head's width out
# from the point `at` the end angle.

shape circularArrow
adj adj1=12500 adj2=1142319 adj3=20457681 adj4=10800000 adj5=12500
a5 = pin(0, adj5, 25000)
most1 = a5 * 2
t = ss * pin(0, adj1, most1)/1e5
half = ss * a5/1e5
to = pin(1, adj3, 21599999)/6e4
from = pin(0, adj4, 21599999)/6e4
rx = cx + t/2 - half
ry = cy + t/2 - half
ix = rx - t
iy = ry - t
mx = rx - t/2
my = ry - t/2
hx = crossx(0,0,cos(to),sin(to),mx,my)
hy = crossy(0,0,cos(to),sin(to),mx,my)
# No further than where the head's back would touch the inner edge.
ri = min(ix, iy)
slope = (hx*hy + sqrt(hx*hx*hy*hy - (hx*hx-ri*ri)*(hy*hy-ri*ri)))/(hx*hx - ri*ri)
turn = mod(atan2(slope, 1) - to, 360)
most2 = abs(if(turn-180, turn-360, turn))*6e4
aim = to + pin(0, adj2, most2)/6e4
tx = crossx(0,0,cos(aim),sin(aim),mx,my)
ty = crossy(0,0,cos(aim),sin(aim),mx,my)
gx = hx + half*cos(aim)
gy = hy + half*sin(aim)
bx = hx - half*cos(aim)
by = hy - half*sin(aim)
fx = crossx(bx,by,gx,gy,rx,ry)
fy = crossy(bx,by,gx,gy,rx,ry)
ccx = crossx(gx,gy,bx,by,ix,iy)
ccy = crossy(gx,gy,bx,by,ix,iy)
wide = hypot(fx-ccx, fy-ccy)/2 - half
sx = crossx(0,0,cos(from),sin(from),rx,ry)
sy = crossy(0,0,cos(from),sin(from),rx,ry)
out = mod(atan2(fy, fx) - from, 360)
back = mod(atan2(ccy, ccx) - from, 360)
qx = crossx(0,0,cos(from),sin(from),mx,my)
qy = crossy(0,0,cos(from),sin(from),mx,my)
text cx-rx*(1-round),cy-ry*(1-round),cx+rx*(1-round),cy+ry*(1-round)
drag cx+tx,cy+ty : adj2 0..most2
drag cx+sx,cy+sy : adj4 0..21599999
drag cx+fx,cy+fy : adj1 0..most1; adj3 1..21599999
drag cx+bx,cy+by : adj5 0..25000
site from-90 cx+qx,cy+qy
site aim cx+gx,cy+gy
site aim+90 cx+tx,cy+ty
site aim+180 cx+bx,cy+by
path
  M cx+sx,cy+sy A rx,ry,from,out L cx+if(wide,fx,gx),cy+if(wide,fy,gy) cx+tx,cy+ty
  cx+if(wide,ccx,bx),cy+if(wide,ccy,by) cx+ccx,cy+ccy A ix,iy,atan2(ccy,ccx),-back Z

shape leftCircularArrow
adj adj1=12500 adj2=-1142319 adj3=1142319 adj4=10800000 adj5=12500
a5 = pin(0, adj5, 25000)
most1 = a5 * 2
t = ss * pin(0, adj1, most1)/1e5
half = ss * a5/1e5
to = pin(1, adj3, 21599999)/6e4
from = pin(0, adj4, 21599999)/6e4
rx = cx + t/2 - half
ry = cy + t/2 - half
ix = rx - t
iy = ry - t
mx = rx - t/2
my = ry - t/2
hx = crossx(0,0,cos(to),sin(to),mx,my)
hy = crossy(0,0,cos(to),sin(to),mx,my)
ri = min(ix, iy)
slope = (hx*hy - sqrt(hx*hx*hy*hy - (hx*hx-ri*ri)*(hy*hy-ri*ri)))/(hx*hx - ri*ri)
turn = mod(atan2(slope, 1) - to, 360)
least2 = -abs(if(turn-180, turn-360, turn))*6e4
aim = to + pin(least2, adj2, 0)/6e4
tx = crossx(0,0,cos(aim),sin(aim),mx,my)
ty = crossy(0,0,cos(aim),sin(aim),mx,my)
gx = hx + half*cos(aim)
gy = hy + half*sin(aim)
bx = hx - half*cos(aim)
by = hy - half*sin(aim)
fx = crossx(bx,by,gx,gy,rx,ry)
fy = crossy(bx,by,gx,gy,rx,ry)
ccx = crossx(gx,gy,bx,by,ix,iy)
ccy = crossy(gx,gy,bx,by,ix,iy)
wide = hypot(fx-ccx, fy-ccy)/2 - half
sx = crossx(0,0,cos(from),sin(from),rx,ry)
sy = crossy(0,0,cos(from),sin(from),rx,ry)
out = mod(from - atan2(fy, fx), 360)
back = mod(from - atan2(ccy, ccx), 360)
qx = crossx(0,0,cos(from),sin(from),mx,my)
qy = crossy(0,0,cos(from),sin(from),mx,my)
text cx-rx*(1-round),cy-ry*(1-round),cx+rx*(1-round),cy+ry*(1-round)
drag cx+tx,cy+ty : adj2 least2..0
drag cx+sx,cy+sy : adj4 0..21599999
drag cx+fx,cy+fy : adj1 0..most1; adj3 1..21599999
drag cx+bx,cy+by : adj5 0..25000
site from+90 cx+qx,cy+qy
site aim cx+gx,cy+gy
site aim-90 cx+tx,cy+ty
site aim+180 cx+bx,cy+by
path
  M cx+sx,cy+sy A rx,ry,from,-out L cx+if(wide,fx,gx),cy+if(wide,fy,gy) cx+tx,cy+ty
  cx+if(wide,ccx,bx),cy+if(wide,ccy,by) cx+ccx,cy+ccy A ix,iy,atan2(ccy,ccx),back Z

shape leftRightCircularArrow
adj adj1=12500 adj2=1142319 adj3=20457681 adj4=11942319 adj5=12500
a5 = pin(0, adj5, 25000)
most1 = a5 * 2
t = ss * pin(0, adj1, most1)/1e5
half = ss * a5/1e5
to = pin(1, adj3, 21599999)/6e4
from = pin(0, adj4, 21599999)/6e4
rx = cx + t/2 - half
ry = cy + t/2 - half
ix = rx - t
iy = ry - t
mx = rx - t/2
my = ry - t/2
hx = crossx(0,0,cos(to),sin(to),mx,my)
hy = crossy(0,0,cos(to),sin(to),mx,my)
ri = min(ix, iy)
slope = (hx*hy + sqrt(hx*hx*hy*hy - (hx*hx-ri*ri)*(hy*hy-ri*ri)))/(hx*hx - ri*ri)
turn = mod(atan2(slope, 1) - to, 360)
most2 = abs(if(turn-180, turn-360, turn))*6e4
lead = pin(0, adj2, most2)/6e4
aim = to + lead
tx = crossx(0,0,cos(aim),sin(aim),mx,my)
ty = crossy(0,0,cos(aim),sin(aim),mx,my)
gx = hx + half*cos(aim)
gy = hy + half*sin(aim)
bx = hx - half*cos(aim)
by = hy - half*sin(aim)
fx = crossx(bx,by,gx,gy,rx,ry)
fy = crossy(bx,by,gx,gy,rx,ry)
ccx = crossx(gx,gy,bx,by,ix,iy)
ccy = crossy(gx,gy,bx,by,ix,iy)
wide = hypot(fx-ccx, fy-ccy)/2 - half
# The other head, at the start.
aim2 = from - lead
h2x = crossx(0,0,cos(from),sin(from),mx,my)
h2y = crossy(0,0,cos(from),sin(from),mx,my)
t2x = crossx(0,0,cos(aim2),sin(aim2),mx,my)
t2y = crossy(0,0,cos(aim2),sin(aim2),mx,my)
g2x = h2x + half*cos(aim2)
g2y = h2y + half*sin(aim2)
b2x = h2x - half*cos(aim2)
b2y = h2y - half*sin(aim2)
f2x = crossx(b2x,b2y,g2x,g2y,rx,ry)
f2y = crossy(b2x,b2y,g2x,g2y,rx,ry)
c2x = crossx(g2x,g2y,b2x,b2y,ix,iy)
c2y = crossy(g2x,g2y,b2x,b2y,ix,iy)
wide2 = hypot(f2x-c2x, f2y-c2y)/2 - half
out = mod(atan2(fy, fx) - atan2(f2y, f2x), 360)
back = mod(atan2(ccy, ccx) - atan2(c2y, c2x), 360)
text cx-rx*(1-round),cy-ry*(1-round),cx+rx*(1-round),cy+ry*(1-round)
drag cx+tx,cy+ty : adj2 0..most2
drag cx+f2x,cy+f2y : adj4 0..21599999
drag cx+fx,cy+fy : adj1 0..most1; adj3 1..21599999
drag cx+bx,cy+by : adj5 0..25000
site aim2-90 cx+t2x,cy+t2y
site aim2 cx+g2x,cy+g2y
site aim cx+gx,cy+gy
site aim+90 cx+tx,cy+ty
site aim+180 cx+bx,cy+by
site aim2+180 cx+b2x,cy+b2y
path
  M cx+t2x,cy+t2y L cx+if(wide2,f2x,g2x),cy+if(wide2,f2y,g2y) cx+f2x,cy+f2y
  A rx,ry,atan2(f2y,f2x),out L cx+if(wide,fx,gx),cy+if(wide,fy,gy) cx+tx,cy+ty
  cx+if(wide,ccx,bx),cy+if(wide,ccy,by) cx+ccx,cy+ccy A ix,iy,atan2(ccy,ccx),-back
  L cx+if(wide2,c2x,b2x),cy+if(wide2,c2y,b2y) Z

# The curved arrows are bands between two quarter ellipses: one ends in the
# head, the other is the band's back, darker. In the arrows to the right and
# down the head's band covers the back; in the other two the back covers it.

shape curvedRightArrow
adj adj1=25000 adj2=50000 adj3=25000
most2 = 5e4 * h/ss
a2 = pin(0, adj2, most2)
t = ss * pin(0, adj1, a2)/1e5
wide = ss * a2/1e5
r = cy - (t + wide)/4
reach = w * sqrt(4*r*r - t*t)/(2*r)
most3 = 1e5 * reach/ss
head = ss * pin(0, adj3, most3)/1e5
dy = r * sqrt(w*w - head*head)/w
x = w - head
y5 = r + dy
y4 = y5 - (wide - t)/2
y6 = h - wide/2
sweep = atan2(dy, head)
part = atan2(t/2, reach)
drag x,y5 : adj1 0..a2
drag w,y4 : adj2 0..most2
drag x,h : adj3 0..most3
site 180 0,r+t/2
site 270 x,y4
site 0 w,y6
site 90 x,y4+wide
site 0 w,t/2
path noline
  M 0,r A w,r,180,-sweep L x,y4 w,y6 x,y4+wide x,y5+t A w,r,180-sweep,sweep Z
path noline fill:darkenLess
  M w,t A w,r,270,part-90 A w,r,180-part,90+part Z
path fill:none
  M 0,r A w,r,180,-sweep L x,y4 w,y6 x,y4+wide x,y5+t A w,r,180-sweep,sweep
  L 0,r A w,r,180,90 L w,t A w,r,270,part-90

shape curvedLeftArrow
adj adj1=25000 adj2=50000 adj3=25000
most2 = 5e4 * h/ss
a2 = pin(0, adj2, most2)
t = ss * pin(0, adj1, a2)/1e5
wide = ss * a2/1e5
r = cy - (t + wide)/4
reach = w * sqrt(4*r*r - t*t)/(2*r)
most3 = 1e5 * reach/ss
head = ss * pin(0, adj3, most3)/1e5
dy = r * sqrt(w*w - head*head)/w
x = head
y5 = r + dy
y4 = y5 - (wide - t)/2
y6 = h - wide/2
sweep = atan2(dy, head)
part = atan2(t/2, reach)
drag x,y5 : adj1 0..a2
drag 0,y4 : adj2 0..most2
drag x,h : adj3 0..most3
site 270 0,t/2
site 270 x,y4
site 180 0,y6
site 90 x,y4+wide
site 0 w,r+t/2
path noline
  M 0,y6 L x,y4 x,y5 A w,r,sweep,part-sweep A w,r,-part,part A w,r,0,sweep L x,y4+wide Z
path noline fill:darkenLess
  M w,r+t A w,r,0,-90 L 0,0 A w,r,270,90 Z
path fill:none
  M reach,r+t/2 A w,r,part,sweep-part L x,y4 0,y6 x,y4+wide x,y5+t A w,r,sweep,-sweep
  L w,r A w,r,0,-90 L 0,t A w,r,270,90

shape curvedUpArrow
adj adj1=25000 adj2=50000 adj3=25000
most2 = 5e4 * w/ss
a2 = pin(0, adj2, most2)
t = ss * pin(0, adj1, a2)/1e5
wide = ss * a2/1e5
r = cx - (t + wide)/4
reach = h * sqrt(4*r*r - t*t)/(2*r)
most3 = 1e5 * reach/ss
head = ss * pin(0, adj3, most3)/1e5
dx = r * sqrt(h*h - head*head)/h
y = head
x5 = r + dx
x4 = x5 - (wide - t)/2
x6 = w - wide/2
sweep = atan2(dx, head)
part = atan2(t/2, reach)
drag x5,y : adj1 0..a2
drag x4,0 : adj2 0..most2
drag w,y : adj3 0..most3
site 270 x6,0
site 180 x4,y
site 90 r+t/2,h
site 270 t/2,0
site 0 x4+wide,y
path noline
  M x6,0 L x4,y x5,y A r,h,90-sweep,sweep-part A r,h,90+part,-part A r,h,90,-sweep L x4+wide,y Z
path noline fill:darkenLess
  M r+t,h A r,h,90,90 L 0,0 A r,h,180,-90 Z
path fill:none
  M r+t/2,reach A r,h,90-part,part-sweep L x4,y x6,0 x4+wide,y x5+t,y A r,h,90-sweep,sweep
  L r,h A r,h,90,90 L t,0 A r,h,180,-90

shape curvedDownArrow
adj adj1=25000 adj2=50000 adj3=25000
most2 = 5e4 * w/ss
a2 = pin(0, adj2, most2)
t = ss * pin(0, adj1, a2)/1e5
wide = ss * a2/1e5
r = cx - (t + wide)/4
reach = h * sqrt(4*r*r - t*t)/(2*r)
most3 = 1e5 * reach/ss
head = ss * pin(0, adj3, most3)/1e5
dx = r * sqrt(h*h - head*head)/h
y = h - head
x5 = r + dx
x4 = x5 - (wide - t)/2
x6 = w - wide/2
sweep = atan2(dx, head)
part = atan2(t/2, reach)
drag x5,y : adj1 0..a2
drag x4,h : adj2 0..most2
drag w,y : adj3 0..most3
site 270 r+t/2,0
site 90 t/2,h
site 180 x4,y
site 90 x6,h
site 0 x4+wide,y
path noline
  M r,0 A r,h,270,sweep L x4,y x6,h x4+wide,y x5+t,y A r,h,270+sweep,-sweep Z
path noline fill:darkenLess
  M t,h A r,h,180,90-part A r,h,270+part,-90-part Z
path fill:none
  M r,0 A r,h,270,sweep L x4,y x6,h x4+wide,y x5+t,y A r,h,270+sweep,-sweep
  L r,0 A r,h,270,-90 L t,h A r,h,180,90-part

shape swooshArrow
adj adj1=25000 adj2=16667
a1 = pin(1, adj1, 75000)
most2 = 7e4 * w/ss
thick = h * a1/1e5
head = ss * pin(0, adj2, most2)/1e5
lean = tan(90/14)
bx = w - head
by = ss/8
fy = by + thick
fx = bx + thick*lean
ex = fx + by*lean
ey = fy + by
ty = ey/2 - h/20
drag bx,by : adj2 0..most2
drag fx,fy : adj1 1..75000
site 90 0,h
site 270 bx-by*lean,0
site 0 w,ty
site 90 ex,ey
path
  M 0,h Q w/6,h/3,bx,by L bx-by*lean,0 w,ty ex,ey fx,fy Q w/4,fy+h/12,0,h Z

shape homePlate
adj adj=50000
most = 1e5 * w/ss
head = ss * pin(0, adj, most)/1e5
text 0,0,w-head/2,h
drag w-head,0 : adj 0..most
site 270 (w-head)/2,0
site 180 0,cy
site 90 (w-head)/2,h
site 0 w,cy
path
  M 0,0 L w-head,0 w,cy w-head,h 0,h Z

shape chevron
adj adj=50000
most = 1e5 * w/ss
head = ss * pin(0, adj, most)/1e5
text if(w-2*head,head,0),0,if(w-2*head,w-head,w),h
drag w-head,0 : adj 0..most
site 270 (w-head)/2,0
site 180 head,cy
site 90 (w-head)/2,h
site 0 w,cy
path
  M 0,0 L w-head,0 w,cy w-head,h 0,h head,cy Z
