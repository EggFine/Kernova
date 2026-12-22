# Lines and connectors. Each runs from the top left corner to the bottom
# right one; a shape's frame mirrors it into place.

shape line straightConnector1
sites none
path fill:none
  M 0,0 L w,h

shape lineInv
sites none
path fill:none
  M 0,h L w,0

shape bentConnector2
sites none
path fill:none
  M 0,0 L w,0 w,h

shape bentConnector3
adj adj1=50000
x = w * adj1/1e5
sites none
drag x,cy : adj1 -2e9..2e9
path fill:none
  M 0,0 L x,0 x,h w,h

shape bentConnector4
adj adj1=50000 adj2=50000
x = w * adj1/1e5
y = h * adj2/1e5
sites none
drag x,y/2 : adj1 -2e9..2e9
drag (x+w)/2,y : adj2 -2e9..2e9
path fill:none
  M 0,0 L x,0 x,y w,y w,h

shape bentConnector5
adj adj1=50000 adj2=50000 adj3=50000
x1 = w * adj1/1e5
x2 = w * adj3/1e5
y = h * adj2/1e5
sites none
drag x1,y/2 : adj1 -2e9..2e9
drag (x1+x2)/2,y : adj2 -2e9..2e9
drag x2,(y+h)/2 : adj3 -2e9..2e9
path fill:none
  M 0,0 L x1,0 x1,y x2,y x2,h w,h

shape curvedConnector2
sites none
path fill:none
  M 0,0 C cx,0,w,cy,w,h

shape curvedConnector3
adj adj1=50000
x = w * adj1/1e5
sites none
drag x,cy : adj1 -2e9..2e9
path fill:none
  M 0,0 C x/2,0,x,h/4,x,cy C x,h*0.75,(x+w)/2,h,w,h

shape curvedConnector4
adj adj1=50000 adj2=50000
x = w * adj1/1e5
y = h * adj2/1e5
xm = (x + w)/2
sites none
drag x,y/2 : adj1 -2e9..2e9
drag xm,y : adj2 -2e9..2e9
path fill:none
  M 0,0 C x/2,0,x,y/4,x,y/2 C x,y*0.75,(x+xm)/2,y,xm,y C (xm+w)/2,y,w,(y+h)/2,w,h

shape curvedConnector5
adj adj1=50000 adj2=50000 adj3=50000
x1 = w * adj1/1e5
x2 = w * adj3/1e5
y = h * adj2/1e5
xm = (x1 + x2)/2
ym = (y + h)/2
sites none
drag x1,y/2 : adj1 -2e9..2e9
drag xm,y : adj2 -2e9..2e9
drag x2,ym : adj3 -2e9..2e9
path fill:none
  M 0,0 C x1/2,0,x1,y/4,x1,y/2 C x1,y*0.75,(x1+xm)/2,y,xm,y
  C (xm+x2)/2,y,x2,(y+ym)/2,x2,ym C x2,(ym+h)/2,(x2+w)/2,h,w,h
