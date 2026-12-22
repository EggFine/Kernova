# Callouts: the ones whose box grows a tail, the ones a line leads from,
# and the arrows that carry a box.

# The cloud's outline, and the folds drawn inside it.
seg cloud
  M 3900,14370 A 6753,9190,-190.4875,123.7806 A 5333,7267,-144.1024,89.9452
  A 4365,5945,-145.8079,99.7230 A 4857,6595,-130.9861,117.2417
  A 5333,7273,-78.7089,109.0269 A 6775,9220,-46.2673,130.2690
  A 5785,7867,0.6250,114.0333 A 6752,9215,22.4516,115.1726
  A 7720,10543,66.2426,75.7110 A 4360,5918,-274.9421,146.7356
  A 4345,5945,-246.8285,152.5189 Z
seg folds
  M 4693,26177 A 4345,5945,86.7420,26.4295
  M 6928,34899 A 4360,5918,73.6105,11.4475
  M 16478,39090 A 6752,9215,137.6242,14.0811
  M 28827,34751 A 6752,9215,6.4533,15.9984
  M 34129,22954 A 5785,7867,-70.2924,70.9174
  M 41798,15354 A 5333,7273,30.3180,27.7515
  M 38324,5426 A 4857,6595,-13.7443,14.8589
  M 29078,3952 A 4857,6595,-149.1815,18.1954
  M 22141,4720 A 4365,5945,-163.4943,17.6864
  M 14000,5192 A 6753,9190,-66.7070,12.3194
  M 4127,15789 A 6753,9190,157.6544,11.8582

shape cloud
text w*2977/21600,h*3262/21600,w*17087/21600,h*17337/21600
site 0 w*0.9992,cy
site 90 cx,h*0.99893
site 180 w*0.0031,cy
site 270 cx,h*0.05717
path box:43200,43200
  @cloud
path fill:none box:43200,43200
  @folds

shape wedgeRectCallout
adj adj1=-20833 adj2=62500
dx = w * adj1/1e5
dy = h * adj2/1e5
x = cx + dx
y = cy + dy
# Above zero when the tail leaves through the top or the bottom.
tall = abs(dy) - abs(dx*h/w)
x1 = w * if(dx, 7, 2)/12
x2 = w * if(dx, 10, 5)/12
y1 = h * if(dy, 7, 2)/12
y2 = h * if(dy, 10, 5)/12
lx = if(tall, 0, if(dx, 0, x))
ly = if(tall, y1, if(dx, y1, y))
tx = if(tall, if(dy, x1, x), x1)
ty = if(tall, if(dy, 0, y), 0)
rx = if(tall, w, if(dx, x, w))
ry = if(tall, y1, if(dx, y, y1))
bx = if(tall, if(dy, x, x1), x1)
by = if(tall, if(dy, y, h), h)
drag x,y : adj1 -2e9..2e9; adj2 -2e9..2e9
site 270 cx,0
site 180 0,cy
site 90 cx,h
site 0 w,cy
site 90 x,y
path
  M 0,0 L x1,0 tx,ty x2,0 w,0 w,y1 rx,ry w,y2 w,h x2,h bx,by x1,h 0,h 0,y2 lx,ly 0,y1 Z

shape wedgeRoundRectCallout
adj adj1=-20833 adj2=62500 adj3=16667
dx = w * adj1/1e5
dy = h * adj2/1e5
x = cx + dx
y = cy + dy
c = ss * pin(0, adj3, 5e4)/1e5
tall = abs(dy) - abs(dx*h/w)
x1 = w * if(dx, 7, 2)/12
x2 = w * if(dx, 10, 5)/12
y1 = h * if(dy, 7, 2)/12
y2 = h * if(dy, 10, 5)/12
lx = if(tall, 0, if(dx, 0, x))
ly = if(tall, y1, if(dx, y1, y))
tx = if(tall, if(dy, x1, x), x1)
ty = if(tall, if(dy, 0, y), 0)
rx = if(tall, w, if(dx, x, w))
ry = if(tall, y1, if(dx, y, y1))
bx = if(tall, if(dy, x, x1), x1)
by = if(tall, if(dy, y, h), h)
text c*round,c*round,w-c*round,h-c*round
drag x,y : adj1 -2e9..2e9; adj2 -2e9..2e9
site 270 cx,0
site 180 0,cy
site 90 cx,h
site 0 w,cy
site 90 x,y
path
  M 0,c A c,c,180,90 L x1,0 tx,ty x2,0 w-c,0 A c,c,270,90 L w,y1 rx,ry w,y2 w,h-c A c,c,0,90
  L x2,h bx,by x1,h c,h A c,c,90,90 L 0,y2 lx,ly 0,y1 Z

shape wedgeEllipseCallout
adj adj1=-20833 adj2=62500
dx = w * adj1/1e5
dy = h * adj2/1e5
x = cx + dx
y = cy + dy
aim = atan2(dy*w, dx*h)
x1 = cx*cos(aim+11)
y1 = cy*sin(aim+11)
x2 = cx*cos(aim-11)
y2 = cy*sin(aim-11)
from = atan2(y1, x1)
sweep = mod(atan2(y2, x2) - from, 360)
text ox,oy,w-ox,h-oy
drag x,y : adj1 -2e9..2e9; adj2 -2e9..2e9
site 270 cx,0
site 180 ox,oy
site 180 0,cy
site 90 ox,h-oy
site 90 cx,h
site 0 w-ox,h-oy
site 0 w,cy
site 270 w-ox,oy
site aim x,y
path
  M x,y L cx+x1,cy+y1 A cx,cy,from,sweep Z

shape cloudCallout
adj adj1=-20833 adj2=62500
dx = w * adj1/1e5
dy = h * adj2/1e5
x = cx + dx
y = cy + dy
# Three bubbles from the point towards the cloud, over the gap between it
# and the ellipse the cloud fills.
aim = atan2(dy*w, dx*h)
gx = cx + cx*cos(aim) - x
gy = cy + cy*sin(aim) - y
far = hypot(gx, gy)
step = (far - ss*11/36)/3
b1 = step + ss/12
b2 = ss*2/9 + 2*step
text w*2977/21600,h*3262/21600,w*17087/21600,h*17337/21600
drag x,y : adj1 -2e9..2e9; adj2 -2e9..2e9
site 180 w*67/21600,cy
site 90 cx,h*21577/21600
site 0 w*21582/21600,cy
site 270 cx,h*1235/21600
site aim x,y
path box:43200,43200
  @cloud
path
  E x,y,ss/36,ss/36
path
  E x+b1*gx/far,y+b1*gy/far,ss/18,ss/18
path
  E x+b2*gx/far,y+b2*gy/far,ss/12,ss/12
path fill:none box:43200,43200
  @folds

shape borderCallout1
adj adj1=18750 adj2=-8333 adj3=112500 adj4=-38333
y1 = h * adj1/1e5
x1 = w * adj2/1e5
y2 = h * adj3/1e5
x2 = w * adj4/1e5
drag x1,y1 : adj2 -2e9..2e9; adj1 -2e9..2e9
drag x2,y2 : adj4 -2e9..2e9; adj3 -2e9..2e9
sites box
path
  R 0,0,w,h
path fill:none
  M x1,y1 L x2,y2

shape borderCallout2
adj adj1=18750 adj2=-8333 adj3=18750 adj4=-16667 adj5=112500 adj6=-46667
y1 = h * adj1/1e5
x1 = w * adj2/1e5
y2 = h * adj3/1e5
x2 = w * adj4/1e5
y3 = h * adj5/1e5
x3 = w * adj6/1e5
drag x1,y1 : adj2 -2e9..2e9; adj1 -2e9..2e9
drag x2,y2 : adj4 -2e9..2e9; adj3 -2e9..2e9
drag x3,y3 : adj6 -2e9..2e9; adj5 -2e9..2e9
sites box
path
  R 0,0,w,h
path fill:none
  M x1,y1 L x2,y2 x3,y3

shape borderCallout3
adj adj1=18750 adj2=-8333 adj3=18750 adj4=-16667 adj5=100000 adj6=-16667 adj7=112963 adj8=-8333
y1 = h * adj1/1e5
x1 = w * adj2/1e5
y2 = h * adj3/1e5
x2 = w * adj4/1e5
y3 = h * adj5/1e5
x3 = w * adj6/1e5
y4 = h * adj7/1e5
x4 = w * adj8/1e5
drag x1,y1 : adj2 -2e9..2e9; adj1 -2e9..2e9
drag x2,y2 : adj4 -2e9..2e9; adj3 -2e9..2e9
drag x3,y3 : adj6 -2e9..2e9; adj5 -2e9..2e9
drag x4,y4 : adj8 -2e9..2e9; adj7 -2e9..2e9
sites box
path
  R 0,0,w,h
path fill:none
  M x1,y1 L x2,y2 x3,y3 x4,y4

shape accentCallout1
adj adj1=18750 adj2=-8333 adj3=112500 adj4=-38333
y1 = h * adj1/1e5
x1 = w * adj2/1e5
y2 = h * adj3/1e5
x2 = w * adj4/1e5
drag x1,y1 : adj2 -2e9..2e9; adj1 -2e9..2e9
drag x2,y2 : adj4 -2e9..2e9; adj3 -2e9..2e9
sites box
path noline
  R 0,0,w,h
path fill:none
  M x1,0 L x1,h
path fill:none
  M x1,y1 L x2,y2

shape accentCallout2
adj adj1=18750 adj2=-8333 adj3=18750 adj4=-16667 adj5=112500 adj6=-46667
y1 = h * adj1/1e5
x1 = w * adj2/1e5
y2 = h * adj3/1e5
x2 = w * adj4/1e5
y3 = h * adj5/1e5
x3 = w * adj6/1e5
drag x1,y1 : adj2 -2e9..2e9; adj1 -2e9..2e9
drag x2,y2 : adj4 -2e9..2e9; adj3 -2e9..2e9
drag x3,y3 : adj6 -2e9..2e9; adj5 -2e9..2e9
sites box
path noline
  R 0,0,w,h
path fill:none
  M x1,0 L x1,h
path fill:none
  M x1,y1 L x2,y2 x3,y3

shape accentCallout3
adj adj1=18750 adj2=-8333 adj3=18750 adj4=-16667 adj5=100000 adj6=-16667 adj7=112963 adj8=-8333
y1 = h * adj1/1e5
x1 = w * adj2/1e5
y2 = h * adj3/1e5
x2 = w * adj4/1e5
y3 = h * adj5/1e5
x3 = w * adj6/1e5
y4 = h * adj7/1e5
x4 = w * adj8/1e5
drag x1,y1 : adj2 -2e9..2e9; adj1 -2e9..2e9
drag x2,y2 : adj4 -2e9..2e9; adj3 -2e9..2e9
drag x3,y3 : adj6 -2e9..2e9; adj5 -2e9..2e9
drag x4,y4 : adj8 -2e9..2e9; adj7 -2e9..2e9
sites box
path noline
  R 0,0,w,h
path fill:none
  M x1,0 L x1,h
path fill:none
  M x1,y1 L x2,y2 x3,y3 x4,y4

shape callout1
adj adj1=18750 adj2=-8333 adj3=112500 adj4=-38333
y1 = h * adj1/1e5
x1 = w * adj2/1e5
y2 = h * adj3/1e5
x2 = w * adj4/1e5
drag x1,y1 : adj2 -2e9..2e9; adj1 -2e9..2e9
drag x2,y2 : adj4 -2e9..2e9; adj3 -2e9..2e9
sites box
path noline
  R 0,0,w,h
path fill:none
  M x1,y1 L x2,y2

shape callout2
adj adj1=18750 adj2=-8333 adj3=18750 adj4=-16667 adj5=112500 adj6=-46667
y1 = h * adj1/1e5
x1 = w * adj2/1e5
y2 = h * adj3/1e5
x2 = w * adj4/1e5
y3 = h * adj5/1e5
x3 = w * adj6/1e5
drag x1,y1 : adj2 -2e9..2e9; adj1 -2e9..2e9
drag x2,y2 : adj4 -2e9..2e9; adj3 -2e9..2e9
drag x3,y3 : adj6 -2e9..2e9; adj5 -2e9..2e9
sites box
path noline
  R 0,0,w,h
path fill:none
  M x1,y1 L x2,y2 x3,y3

shape callout3
adj adj1=18750 adj2=-8333 adj3=18750 adj4=-16667 adj5=100000 adj6=-16667 adj7=112963 adj8=-8333
y1 = h * adj1/1e5
x1 = w * adj2/1e5
y2 = h * adj3/1e5
x2 = w * adj4/1e5
y3 = h * adj5/1e5
x3 = w * adj6/1e5
y4 = h * adj7/1e5
x4 = w * adj8/1e5
drag x1,y1 : adj2 -2e9..2e9; adj1 -2e9..2e9
drag x2,y2 : adj4 -2e9..2e9; adj3 -2e9..2e9
drag x3,y3 : adj6 -2e9..2e9; adj5 -2e9..2e9
drag x4,y4 : adj8 -2e9..2e9; adj7 -2e9..2e9
sites box
path noline
  R 0,0,w,h
path fill:none
  M x1,y1 L x2,y2 x3,y3 x4,y4

shape accentBorderCallout1
adj adj1=18750 adj2=-8333 adj3=112500 adj4=-38333
y1 = h * adj1/1e5
x1 = w * adj2/1e5
y2 = h * adj3/1e5
x2 = w * adj4/1e5
drag x1,y1 : adj2 -2e9..2e9; adj1 -2e9..2e9
drag x2,y2 : adj4 -2e9..2e9; adj3 -2e9..2e9
sites box
path
  R 0,0,w,h
path fill:none
  M x1,0 L x1,h
path fill:none
  M x1,y1 L x2,y2

shape accentBorderCallout2
adj adj1=18750 adj2=-8333 adj3=18750 adj4=-16667 adj5=112500 adj6=-46667
y1 = h * adj1/1e5
x1 = w * adj2/1e5
y2 = h * adj3/1e5
x2 = w * adj4/1e5
y3 = h * adj5/1e5
x3 = w * adj6/1e5
drag x1,y1 : adj2 -2e9..2e9; adj1 -2e9..2e9
drag x2,y2 : adj4 -2e9..2e9; adj3 -2e9..2e9
drag x3,y3 : adj6 -2e9..2e9; adj5 -2e9..2e9
sites box
path
  R 0,0,w,h
path fill:none
  M x1,0 L x1,h
path fill:none
  M x1,y1 L x2,y2 x3,y3

shape accentBorderCallout3
adj adj1=18750 adj2=-8333 adj3=18750 adj4=-16667 adj5=100000 adj6=-16667 adj7=112963 adj8=-8333
y1 = h * adj1/1e5
x1 = w * adj2/1e5
y2 = h * adj3/1e5
x2 = w * adj4/1e5
y3 = h * adj5/1e5
x3 = w * adj6/1e5
y4 = h * adj7/1e5
x4 = w * adj8/1e5
drag x1,y1 : adj2 -2e9..2e9; adj1 -2e9..2e9
drag x2,y2 : adj4 -2e9..2e9; adj3 -2e9..2e9
drag x3,y3 : adj6 -2e9..2e9; adj5 -2e9..2e9
drag x4,y4 : adj8 -2e9..2e9; adj7 -2e9..2e9
sites box
path
  R 0,0,w,h
path fill:none
  M x1,0 L x1,h
path fill:none
  M x1,y1 L x2,y2 x3,y3 x4,y4

# Boxes with arrows: adj1 to adj3 are the arrow's, as for the block arrows,
# and adj4 how much of the length the box takes.

shape rightArrowCallout
adj adj1=25000 adj2=25000 adj3=25000 adj4=64977
most2 = 5e4 * h/ss
a2 = pin(0, adj2, most2)
most1 = a2 * 2
t = ss * pin(0, adj1, most1)/2e5
most3 = 1e5 * w/ss
a3 = pin(0, adj3, most3)
most4 = 1e5 - a3*ss/w
x2 = w * pin(0, adj4, most4)/1e5
x3 = w - ss*a3/1e5
half = ss * a2/1e5
text 0,0,x2,h
drag x3,cy-t : adj1 0..most1
drag w,cy-half : adj2 0..most2
drag x3,0 : adj3 0..most3
drag x2,h : adj4 0..most4
site 270 x2/2,0
site 180 0,cy
site 90 x2/2,h
site 0 w,cy
path
  M 0,0 L x2,0 x2,cy-t x3,cy-t x3,cy-half w,cy x3,cy+half x3,cy+t x2,cy+t x2,h 0,h Z

shape leftArrowCallout
adj adj1=25000 adj2=25000 adj3=25000 adj4=64977
most2 = 5e4 * h/ss
a2 = pin(0, adj2, most2)
most1 = a2 * 2
t = ss * pin(0, adj1, most1)/2e5
most3 = 1e5 * w/ss
a3 = pin(0, adj3, most3)
most4 = 1e5 - a3*ss/w
x2 = w - w*pin(0, adj4, most4)/1e5
x1 = ss*a3/1e5
half = ss * a2/1e5
text x2,0,w,h
drag x1,cy-t : adj1 0..most1
drag 0,cy-half : adj2 0..most2
drag x1,0 : adj3 0..most3
drag x2,h : adj4 0..most4
site 270 (x2+w)/2,0
site 180 0,cy
site 90 (x2+w)/2,h
site 0 w,cy
path
  M 0,cy L x1,cy-half x1,cy-t x2,cy-t x2,0 w,0 w,h x2,h x2,cy+t x1,cy+t x1,cy+half Z

shape upArrowCallout
adj adj1=25000 adj2=25000 adj3=25000 adj4=64977
most2 = 5e4 * w/ss
a2 = pin(0, adj2, most2)
most1 = a2 * 2
t = ss * pin(0, adj1, most1)/2e5
most3 = 1e5 * h/ss
a3 = pin(0, adj3, most3)
most4 = 1e5 - a3*ss/h
y2 = h - h*pin(0, adj4, most4)/1e5
y1 = ss*a3/1e5
half = ss * a2/1e5
text 0,y2,w,h
drag cx-t,y1 : adj1 0..most1
drag cx-half,0 : adj2 0..most2
drag w,y1 : adj3 0..most3
drag 0,y2 : adj4 0..most4
site 270 cx,0
site 180 0,(y2+h)/2
site 90 cx,h
site 0 w,(y2+h)/2
path
  M 0,y2 L cx-t,y2 cx-t,y1 cx-half,y1 cx,0 cx+half,y1 cx+t,y1 cx+t,y2 w,y2 w,h 0,h Z

shape downArrowCallout
adj adj1=25000 adj2=25000 adj3=25000 adj4=64977
most2 = 5e4 * w/ss
a2 = pin(0, adj2, most2)
most1 = a2 * 2
t = ss * pin(0, adj1, most1)/2e5
most3 = 1e5 * h/ss
a3 = pin(0, adj3, most3)
most4 = 1e5 - a3*ss/h
y2 = h * pin(0, adj4, most4)/1e5
y3 = h - ss*a3/1e5
half = ss * a2/1e5
text 0,0,w,y2
drag cx-t,y3 : adj1 0..most1
drag cx-half,h : adj2 0..most2
drag w,y3 : adj3 0..most3
drag 0,y2 : adj4 0..most4
site 270 cx,0
site 180 0,y2/2
site 90 cx,h
site 0 w,y2/2
path
  M 0,0 L w,0 w,y2 cx+t,y2 cx+t,y3 cx+half,y3 cx,h cx-half,y3 cx-t,y3 cx-t,y2 0,y2 Z

shape leftRightArrowCallout
adj adj1=25000 adj2=25000 adj3=25000 adj4=48123
most2 = 5e4 * h/ss
a2 = pin(0, adj2, most2)
most1 = a2 * 2
t = ss * pin(0, adj1, most1)/2e5
most3 = 5e4 * w/ss
a3 = pin(0, adj3, most3)
most4 = 1e5 - a3*ss/cx
b = cx * pin(0, adj4, most4)/1e5
x1 = ss*a3/1e5
half = ss * a2/1e5
text cx-b,0,cx+b,h
drag x1,cy-t : adj1 0..most1
drag 0,cy-half : adj2 0..most2
drag x1,0 : adj3 0..most3
drag cx-b,h : adj4 0..most4
sites box
path
  M 0,cy L x1,cy-half x1,cy-t cx-b,cy-t cx-b,0 cx+b,0 cx+b,cy-t w-x1,cy-t w-x1,cy-half w,cy
  w-x1,cy+half w-x1,cy+t cx+b,cy+t cx+b,h cx-b,h cx-b,cy+t x1,cy+t x1,cy+half Z

shape upDownArrowCallout
adj adj1=25000 adj2=25000 adj3=25000 adj4=48123
most2 = 5e4 * w/ss
a2 = pin(0, adj2, most2)
most1 = a2 * 2
t = ss * pin(0, adj1, most1)/2e5
most3 = 5e4 * h/ss
a3 = pin(0, adj3, most3)
most4 = 1e5 - a3*ss/cy
b = cy * pin(0, adj4, most4)/1e5
y1 = ss*a3/1e5
half = ss * a2/1e5
text 0,cy-b,w,cy+b
drag cx-t,y1 : adj1 0..most1
drag cx-half,0 : adj2 0..most2
drag w,y1 : adj3 0..most3
drag 0,cy-b : adj4 0..most4
sites box
path
  M 0,cy-b L cx-t,cy-b cx-t,y1 cx-half,y1 cx,0 cx+half,y1 cx+t,y1 cx+t,cy-b w,cy-b w,cy+b
  cx+t,cy+b cx+t,h-y1 cx+half,h-y1 cx,h cx-half,h-y1 cx-t,h-y1 cx-t,cy+b 0,cy+b Z

shape quadArrowCallout
adj adj1=18515 adj2=18515 adj3=18515 adj4=48123
a2 = pin(0, adj2, 5e4)
most1 = a2 * 2
a1 = pin(0, adj1, most1)
most3 = 5e4 - a2
a3 = pin(0, adj3, most3)
most4 = 1e5 - 2*a3
a4 = pin(a1, adj4, most4)
t = ss * a1/2e5
half = ss * a2/1e5
head = ss * a3/1e5
bx = w * a4/2e5
by = h * a4/2e5
text cx-bx,cy-by,cx+bx,cy+by
drag cx-t,head : adj1 0..most1
drag cx-half,0 : adj2 0..5e4
drag w,head : adj3 0..most3
drag 0,cy-by : adj4 a1..most4
sites box
path
  M 0,cy L head,cy-half head,cy-t cx-bx,cy-t cx-bx,cy-by cx-t,cy-by cx-t,head cx-half,head
  cx,0 cx+half,head cx+t,head cx+t,cy-by cx+bx,cy-by cx+bx,cy-t w-head,cy-t w-head,cy-half
  w,cy w-head,cy+half w-head,cy+t cx+bx,cy+t cx+bx,cy+by cx+t,cy+by cx+t,h-head cx+half,h-head
  cx,h cx-half,h-head cx-t,h-head cx-t,cy+by cx-bx,cy+by cx-bx,cy+t head,cy+t head,cy+half Z
